//! Files and folders packed into one ZIP or 7z attachment, for 用 Waft 发送 in Explorer's menu
//! (src/system/explorer_menu.rs, #145) and for a folder dropped on the window.
//!
//! Packed here, off the UI thread, straight into memory and never past the attachment limit:
//! nothing is written next to the user's files or left in a temporary folder, and no other
//! program has to be installed. A file that can't be read stops the whole archive and is
//! named, so nobody sends an archive that quietly lacks a file.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Cursor, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::SystemTime;

/// How the files chosen in Explorer go into the letter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Format {
    /// Each file as it is; a folder, which can't be attached, as a ZIP of its own.
    Attach,
    Zip,
    SevenZ,
}

impl Format {
    /// Its name on the command line and between two starts of the app.
    pub fn name(self) -> &'static str {
        match self {
            Format::Attach => "attach",
            Format::Zip => "zip",
            Format::SevenZ => "7z",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        [Format::Attach, Format::Zip, Format::SevenZ].into_iter().find(|f| f.name() == name)
    }

    /// The archive's extension (a folder's, for [`Format::Attach`]).
    fn extension(self) -> &'static str {
        if self == Format::SevenZ { "7z" } else { "zip" }
    }

    pub(super) fn mime(self) -> &'static str {
        if self == Format::SevenZ { "application/x-7z-compressed" } else { "application/zip" }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum PackError {
    /// The archive would be larger than an attachment may be.
    TooLarge,
    Cancelled,
    /// This file or folder can't be read.
    Unreadable(String),
    Failed(String),
}

/// The archive's name: the folder's or the file's own, or for several the folder they are in,
/// as 7-Zip names it.
pub(super) fn archive_name(format: Format, paths: &[PathBuf]) -> String {
    let own = |path: &Path| {
        let name = if path.is_dir() { path.file_name() } else { path.file_stem() };
        name.map(|n| n.to_string_lossy().into_owned())
    };
    let name = match paths {
        [one] => own(one),
        [first, ..] => first.parent().and_then(Path::file_name).map(|n| n.to_string_lossy().into_owned()).or_else(|| own(first)),
        [] => None,
    };
    format!("{}.{}", name.unwrap_or_else(|| "archive".into()), format.extension())
}

/// One file or folder of the archive.
struct Entry {
    /// Its place in the archive, `/` between folders.
    name: String,
    path: PathBuf,
    folder: bool,
    size: u64,
    modified: Option<SystemTime>,
}

fn unreadable(path: &Path) -> PackError {
    PackError::Unreadable(path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned())
}

/// Everything under `paths`, each folder before what is in it.
fn entries(paths: &[PathBuf], cancel: &AtomicBool) -> Result<Vec<Entry>, PackError> {
    let mut found = Vec::new();
    let mut taken = HashSet::new();
    for path in paths {
        let name = path.file_name().ok_or_else(|| unreadable(path))?.to_string_lossy().into_owned();
        walk(path, unique(name, &mut taken), &mut Vec::new(), &mut found, cancel)?;
    }
    Ok(found)
}

/// A search's results can hold two files of the same name from different folders.
fn unique(name: String, taken: &mut HashSet<String>) -> String {
    let (stem, extension) = match name.rfind('.') {
        Some(at) if at > 0 => name.split_at(at),
        _ => (name.as_str(), ""),
    };
    let mut free = name.clone();
    let mut n = 2;
    while !taken.insert(free.to_lowercase()) {
        free = format!("{stem} ({n}){extension}");
        n += 1;
    }
    free
}

fn walk(path: &Path, name: String, above: &mut Vec<PathBuf>, found: &mut Vec<Entry>, cancel: &AtomicBool) -> Result<(), PackError> {
    if cancel.load(Ordering::Relaxed) {
        return Err(PackError::Cancelled);
    }
    // Links are followed: what they lead to is what the user sees in the folder.
    let meta = fs::metadata(path).map_err(|_| unreadable(path))?;
    let folder = meta.is_dir();
    found.push(Entry { name: name.clone(), path: path.to_owned(), folder, size: if folder { 0 } else { meta.len() }, modified: meta.modified().ok() });
    if !folder {
        return Ok(());
    }
    let real = path.canonicalize().map_err(|_| unreadable(path))?;
    // A link back to a folder it is in would never end: the folder is there, once.
    if above.contains(&real) {
        return Ok(());
    }
    above.push(real);
    let mut inside = fs::read_dir(path)
        .and_then(|items| items.map(|item| item.map(|i| i.file_name())).collect::<io::Result<Vec<_>>>())
        .map_err(|_| unreadable(path))?;
    inside.sort();
    for item in inside {
        walk(&path.join(&item), format!("{name}/{}", item.to_string_lossy()), above, found, cancel)?;
    }
    above.pop();
    Ok(())
}

/// What stopped the packing, kept beside the libraries' own errors, which only pass it on.
#[derive(Clone, Default)]
struct Stopped {
    too_large: Rc<Cell<bool>>,
    unreadable: Rc<RefCell<Option<PathBuf>>>,
}

/// The archive in memory, refusing to grow past `limit`.
struct Bounded {
    bytes: Cursor<Vec<u8>>,
    limit: u64,
    stopped: Stopped,
}

impl Write for Bounded {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if self.bytes.position() + data.len() as u64 > self.limit {
            self.stopped.too_large.set(true);
            return Err(io::Error::other("the archive is too large"));
        }
        self.bytes.write(data)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Seek for Bounded {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.bytes.seek(to)
    }
}

/// A file of the archive, open only while it is read.
struct Source {
    path: PathBuf,
    file: Option<File>,
    done: bool,
    cancel: Arc<AtomicBool>,
    stopped: Stopped,
}

impl Read for Source {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.done || buf.is_empty() {
            return Ok(0);
        }
        if self.cancel.load(Ordering::Relaxed) {
            return Err(io::Error::other("cancelled"));
        }
        let read = match &mut self.file {
            Some(file) => file.read(buf),
            None => File::open(&self.path).and_then(|file| self.file.insert(file).read(buf)),
        };
        match read {
            Ok(0) => {
                self.done = true;
                self.file = None;
                Ok(0)
            }
            Err(e) if e.kind() != io::ErrorKind::Interrupted => {
                *self.stopped.unreadable.borrow_mut() = Some(self.path.clone());
                Err(e)
            }
            read => read,
        }
    }
}

/// Packs `paths` as `format`, at most `limit` bytes. Blocking: not on the UI thread.
pub(super) fn pack(format: Format, paths: &[PathBuf], limit: u64, cancel: &Arc<AtomicBool>) -> Result<Vec<u8>, PackError> {
    let entries = entries(paths, cancel)?;
    let stopped = Stopped::default();
    let out = Bounded { bytes: Cursor::new(Vec::new()), limit, stopped: stopped.clone() };
    let source = |entry: &Entry| Source {
        path: entry.path.clone(),
        file: None,
        done: false,
        cancel: cancel.clone(),
        stopped: stopped.clone(),
    };
    let packed = if format == Format::SevenZ { seven_z(&entries, out, source) } else { zip(&entries, out, source) };
    packed.map(|out| out.bytes.into_inner()).map_err(|message| {
        if cancel.load(Ordering::Relaxed) {
            PackError::Cancelled
        } else if stopped.too_large.get() {
            PackError::TooLarge
        } else if let Some(path) = stopped.unreadable.take() {
            unreadable(&path)
        } else {
            PackError::Failed(message)
        }
    })
}

fn zip(entries: &[Entry], out: Bounded, source: impl Fn(&Entry) -> Source) -> Result<Bounded, String> {
    let mut archive = zip::ZipWriter::new(out);
    let failed = |e: zip::result::ZipError| e.to_string();
    for entry in entries {
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .last_modified_time(entry.modified.and_then(zip_time).unwrap_or_default())
            // Sizes past 4 GB need the longer fields, which old programs can't read.
            .large_file(entry.size >= u64::from(u32::MAX));
        if entry.folder {
            archive.add_directory(entry.name.as_str(), options).map_err(failed)?;
        } else {
            archive.start_file(entry.name.as_str(), options).map_err(failed)?;
            io::copy(&mut source(entry), &mut archive).map_err(|e| e.to_string())?;
        }
    }
    archive.finish().map_err(failed)
}

/// ZIP keeps the local time, from 1980 on.
fn zip_time(time: SystemTime) -> Option<zip::DateTime> {
    use chrono::{Datelike, Timelike};
    let time = chrono::DateTime::<chrono::Local>::from(time);
    zip::DateTime::from_date_and_time(
        u16::try_from(time.year()).ok()?,
        time.month() as u8,
        time.day() as u8,
        time.hour() as u8,
        time.minute() as u8,
        time.second() as u8,
    )
    .ok()
}

fn seven_z(entries: &[Entry], out: Bounded, source: impl Fn(&Entry) -> Source) -> Result<Bounded, String> {
    use sevenz_rust2::{ArchiveEntry, ArchiveWriter, SourceReader};
    let failed = |e: sevenz_rust2::Error| e.to_string();
    let mut archive = ArchiveWriter::new(out).map_err(failed)?;
    let described = |entry: &Entry| {
        let mut described = if entry.folder { ArchiveEntry::new_directory(&entry.name) } else { ArchiveEntry::new_file(&entry.name) };
        if let Some(time) = entry.modified.and_then(|t| t.try_into().ok()) {
            described.last_modified_date = time;
            described.has_last_modified_date = true;
        }
        // As 7-Zip writes them: Windows' attribute, and the Unix mode in the upper half. An
        // entry with neither is unpacked with no permissions at all on macOS and Linux.
        let (attribute, mode) = if entry.folder { (0x10, 0o040_755) } else { (0x20, 0o100_644) };
        described.has_windows_attributes = true;
        described.windows_attributes = attribute | 0x8000 | (mode << 16);
        described
    };
    // Folders and empty files have no data of their own.
    let (full, empty): (Vec<&Entry>, Vec<&Entry>) = entries.iter().partition(|e| !e.folder && e.size > 0);
    for entry in empty {
        archive.push_archive_entry::<Source>(described(entry), None).map_err(failed)?;
    }
    // All of them in one block, as 7-Zip packs: small files alike pack far better together.
    if !full.is_empty() {
        let files = full.iter().map(|e| described(e)).collect();
        archive.push_archive_entries(files, full.iter().map(|e| SourceReader::new(source(e))).collect()).map_err(failed)?;
    }
    archive.finish().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMIT: u64 = 20 * 1024 * 1024;

    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("waft-pack-{}", uuid::Uuid::new_v4()));
            fs::create_dir_all(&dir).unwrap();
            Folder(dir)
        }

        fn file(&self, name: &str, data: &[u8]) -> PathBuf {
            let path = self.0.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, data).unwrap();
            path
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn go() -> Arc<AtomicBool> {
        Arc::new(AtomicBool::new(false))
    }

    /// Bytes that don't compress.
    fn noise(len: usize) -> Vec<u8> {
        let mut x = 0x9e37_79b9_7f4a_7c15u64;
        (0..len)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                x as u8
            })
            .collect()
    }

    /// The names and contents of an archive, folders with no contents.
    fn read(format: Format, bytes: &[u8]) -> Vec<(String, Option<Vec<u8>>)> {
        let mut found = Vec::new();
        if format == Format::SevenZ {
            let mut archive = sevenz_rust2::ArchiveReader::new(Cursor::new(bytes), sevenz_rust2::Password::empty()).unwrap();
            archive
                .for_each_entries(|entry, data| {
                    let mut contents = Vec::new();
                    data.read_to_end(&mut contents)?;
                    found.push((entry.name().to_owned(), (!entry.is_directory()).then_some(contents)));
                    Ok(true)
                })
                .unwrap();
        } else {
            let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
            for i in 0..archive.len() {
                let mut file = archive.by_index(i).unwrap();
                let mut contents = Vec::new();
                file.read_to_end(&mut contents).unwrap();
                found.push((file.name().unwrap().trim_end_matches('/').to_owned(), (!file.is_dir()).then_some(contents)));
            }
        }
        found.sort();
        found
    }

    #[test]
    fn a_folder_comes_back_as_it_was() {
        let dir = Folder::new();
        dir.file("项目资料/说明 1.txt", "第一行\n".repeat(400).as_bytes());
        dir.file("项目资料/图/a.bin", &noise(300_000));
        dir.file("项目资料/空.txt", b"");
        fs::create_dir(dir.0.join("项目资料/空文件夹")).unwrap();
        let folder = dir.0.join("项目资料");
        for format in [Format::Zip, Format::SevenZ] {
            let bytes = pack(format, std::slice::from_ref(&folder), LIMIT, &go()).unwrap();
            let expected = vec![
                ("项目资料".to_owned(), None),
                ("项目资料/图".to_owned(), None),
                ("项目资料/图/a.bin".to_owned(), Some(noise(300_000))),
                ("项目资料/空.txt".to_owned(), Some(Vec::new())),
                ("项目资料/空文件夹".to_owned(), None),
                ("项目资料/说明 1.txt".to_owned(), Some("第一行\n".repeat(400).into_bytes())),
            ];
            let mut expected = expected;
            expected.sort();
            assert_eq!(read(format, &bytes), expected, "{format:?}");
        }
    }

    #[test]
    fn the_archive_is_named_after_what_is_in_it() {
        let dir = Folder::new();
        let folder = dir.0.join("版本 1.2");
        fs::create_dir(&folder).unwrap();
        let a = dir.file("版本 1.2/报告.final.docx", b"a");
        let b = dir.file("版本 1.2/b.txt", b"b");
        assert_eq!(archive_name(Format::Zip, std::slice::from_ref(&folder)), "版本 1.2.zip");
        assert_eq!(archive_name(Format::Attach, &[folder]), "版本 1.2.zip");
        assert_eq!(archive_name(Format::SevenZ, std::slice::from_ref(&a)), "报告.final.7z");
        assert_eq!(archive_name(Format::Zip, &[a, b]), "版本 1.2.zip");
        assert_eq!(archive_name(Format::Zip, &[]), "archive.zip");
    }

    #[test]
    fn files_of_the_same_name_are_all_kept() {
        let dir = Folder::new();
        let paths = vec![dir.file("a/x.txt", b"1"), dir.file("b/X.txt", b"2"), dir.file("c/x.txt", b"3")];
        for format in [Format::Zip, Format::SevenZ] {
            let mut found = read(format, &pack(format, &paths, LIMIT, &go()).unwrap());
            found.sort_by(|a, b| a.1.cmp(&b.1));
            let found: Vec<_> = found.iter().map(|(n, d)| (n.as_str(), d.as_deref().unwrap())).collect();
            assert_eq!(found, [("x.txt", &b"1"[..]), ("X (2).txt", b"2"), ("x (3).txt", b"3")]);
        }
    }

    #[test]
    fn an_archive_past_the_limit_is_refused() {
        let dir = Folder::new();
        let path = dir.file("big.bin", &noise(200_000));
        for format in [Format::Zip, Format::SevenZ] {
            assert_eq!(pack(format, std::slice::from_ref(&path), 100_000, &go()), Err(PackError::TooLarge));
            assert!(pack(format, std::slice::from_ref(&path), 210_000, &go()).is_ok());
        }
        // A large file that packs small is fine: the limit is the attachment's.
        let zeros = dir.file("zeros.bin", &vec![0; 3_000_000]);
        assert!(pack(Format::Zip, &[zeros], 100_000, &go()).unwrap().len() < 10_000);
    }

    #[test]
    fn a_missing_file_is_named_and_nothing_is_packed() {
        let dir = Folder::new();
        let paths = vec![dir.file("here.txt", b"1"), dir.0.join("没有.txt")];
        for format in [Format::Zip, Format::SevenZ] {
            assert_eq!(pack(format, &paths, LIMIT, &go()), Err(PackError::Unreadable("没有.txt".into())));
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_file_that_cannot_be_read_is_named() {
        use std::os::unix::fs::PermissionsExt;
        let dir = Folder::new();
        dir.file("f/ok.txt", b"1");
        let closed = dir.file("f/合同.pdf", b"2");
        fs::set_permissions(&closed, fs::Permissions::from_mode(0)).unwrap();
        if File::open(&closed).is_ok() {
            return; // Run as root.
        }
        for format in [Format::Zip, Format::SevenZ] {
            assert_eq!(pack(format, &[dir.0.join("f")], LIMIT, &go()), Err(PackError::Unreadable("合同.pdf".into())));
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_link_back_to_its_own_folder_ends() {
        let dir = Folder::new();
        dir.file("f/a.txt", b"1");
        std::os::unix::fs::symlink(dir.0.join("f"), dir.0.join("f/again")).unwrap();
        let found = read(Format::Zip, &pack(Format::Zip, &[dir.0.join("f")], LIMIT, &go()).unwrap());
        let names: Vec<_> = found.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["f", "f/a.txt", "f/again"]);
    }

    #[test]
    fn packing_stops_when_cancelled() {
        let dir = Folder::new();
        let path = dir.file("a.txt", b"1");
        let cancel = Arc::new(AtomicBool::new(true));
        assert_eq!(pack(Format::Zip, &[path], LIMIT, &cancel), Err(PackError::Cancelled));
    }

    #[test]
    fn a_format_keeps_its_name() {
        for format in [Format::Attach, Format::Zip, Format::SevenZ] {
            assert_eq!(Format::parse(format.name()), Some(format));
        }
        assert_eq!(Format::parse("rar"), None);
    }

    /// The archives as other programs read them (`bsdtar` is part of macOS).
    #[cfg(target_os = "macos")]
    #[test]
    fn other_programs_read_the_archives() {
        let dir = Folder::new();
        dir.file("资料/a.txt", "内容".as_bytes());
        dir.file("资料/图/b.bin", &noise(50_000));
        for format in [Format::Zip, Format::SevenZ] {
            let archive = dir.file(&format!("out.{}", format.extension()), &pack(format, &[dir.0.join("资料")], LIMIT, &go()).unwrap());
            let to = dir.0.join(format!("back-{}", format.extension()));
            fs::create_dir(&to).unwrap();
            let done = std::process::Command::new("/usr/bin/bsdtar").arg("-xf").arg(&archive).arg("-C").arg(&to).env("LC_ALL", "en_US.UTF-8").status().unwrap();
            assert!(done.success(), "{format:?}");
            assert_eq!(fs::read(to.join("资料/a.txt")).unwrap(), "内容".as_bytes());
            assert_eq!(fs::read(to.join("资料/图/b.bin")).unwrap(), noise(50_000));
        }
    }
}
