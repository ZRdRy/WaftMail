//! 用 Waft 发送 (src/system/send_files.rs, #145) end to end: the release binary with a letter
//! opening for the files another start of it brings, for the files of its own command line, and
//! on Windows for what is selected in Explorer, through the entries of Explorer's own menu.
//! What is checked is what the app says of each letter (`--demo system-send-files`,
//! src/system/demo.rs) and the archives themselves, as they are stored with the draft.

use std::io::{BufRead, BufReader, Read as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{mpsc, Mutex};
use std::time::{Duration, Instant};

/// One app on screen at a time.
static SERIAL: Mutex<()> = Mutex::new(());

fn app() -> Command {
    Command::new(std::env::var_os("WAFT_E2E_APP").unwrap_or_else(|| env!("CARGO_BIN_EXE_waftmail-native").into()))
}

/// The running app and what it prints.
struct Waft {
    child: Child,
    lines: mpsc::Receiver<String>,
    seen: Vec<String>,
}

impl Drop for Waft {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Waft {
    fn start(command: &mut Command) -> Waft {
        let mut child = command.stdout(Stdio::piped()).stderr(Stdio::null()).spawn().expect("start the app");
        let stdout = child.stdout.take().unwrap();
        let (tx, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                let _ = tx.send(line);
            }
        });
        Waft { child, lines, seen: Vec::new() }
    }

    /// The next line that starts with `prefix`, without it.
    fn says(&mut self, prefix: &str) -> String {
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(90) {
            let Ok(line) = self.lines.recv_timeout(Duration::from_millis(200)) else { continue };
            let Some(line) = line.strip_prefix("system: ") else { continue };
            eprintln!("{line}");
            self.seen.push(line.to_owned());
            assert!(!line.starts_with("FAIL"), "{:#?}", self.seen);
            if let Some(rest) = line.strip_prefix(prefix) {
                return rest.trim().to_owned();
            }
        }
        panic!("the app did not say `{prefix}`: {:#?}", self.seen);
    }
}

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let dir = std::env::temp_dir().join(format!("waft-send-files-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("out")).unwrap();
        Folder(dir)
    }

    fn file(&self, name: &str, data: &[u8]) -> PathBuf {
        // Explorer takes no `/` in a path.
        let path = self.0.join(name.replace('/', std::path::MAIN_SEPARATOR_STR));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, data).unwrap();
        path
    }

    fn waft(&self, demo: &str) -> Command {
        let mut command = app();
        command
            .args(["--lang", "zh-CN", "--data-dir"])
            .arg(self.0.join("data"))
            .args(["--seed", "--demo", demo])
            .env("WAFT_SEND_FILES_OUT", self.0.join("out"));
        command
    }

    /// Another start, with files: it hands them over and ends.
    fn send(&self, format: &str, paths: &[&Path]) {
        let started = Instant::now();
        let done = app().arg("--data-dir").arg(self.0.join("data")).args(["--send", format]).args(paths).output().unwrap();
        assert!(done.status.success(), "{done:?}");
        assert!(started.elapsed() < Duration::from_secs(10));
        assert!(String::from_utf8_lossy(&done.stderr).contains("already running on this data directory"), "{done:?}");
    }

    fn stored(&self, name: &str) -> Vec<u8> {
        std::fs::read(self.0.join("out").join(name)).unwrap()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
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

/// The files of an archive and what is in them.
fn unpacked(name: &str, bytes: Vec<u8>) -> Vec<(String, Vec<u8>)> {
    let bytes = std::io::Cursor::new(bytes);
    let mut found = Vec::new();
    if name.ends_with(".7z") {
        let mut archive = sevenz_rust2::ArchiveReader::new(bytes, sevenz_rust2::Password::empty()).unwrap();
        archive
            .for_each_entries(|entry, data| {
                let mut contents = Vec::new();
                data.read_to_end(&mut contents)?;
                if !entry.is_directory() {
                    found.push((entry.name().to_owned(), contents));
                }
                Ok(true)
            })
            .unwrap();
    } else {
        let mut archive = zip::ZipArchive::new(bytes).unwrap();
        for i in 0..archive.len() {
            let mut file = archive.by_index(i).unwrap();
            if !file.is_dir() {
                let mut contents = Vec::new();
                file.read_to_end(&mut contents).unwrap();
                found.push((file.name().unwrap().into_owned(), contents));
            }
        }
    }
    found.sort();
    found
}

#[test]
fn files_from_another_start_open_in_a_new_letter() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Folder::new("handed");
    let report = dir.file("项目资料/报告 1.txt", "第一行\n".repeat(50).as_bytes());
    dir.file("项目资料/图/a.bin", &noise(200_000));
    let folder = dir.0.join("项目资料");
    let mut waft = Waft::start(&mut dir.waft("system-send-files:6:locked"));
    waft.says("ready");

    // A folder as a ZIP: there once the letter is closed, and in the draft opened again.
    dir.send("zip", &[&folder]);
    assert_eq!(waft.says("letter 1"), r#"files ["项目资料.zip"] says []"#);
    assert_eq!(waft.says("stored 1"), r#"["项目资料.zip"]"#);
    assert_eq!(waft.says("again 1"), r#"["项目资料.zip"]"#);
    let whole = vec![("项目资料/图/a.bin".to_owned(), noise(200_000)), ("项目资料/报告 1.txt".to_owned(), "第一行\n".repeat(50).into_bytes())];
    assert_eq!(unpacked(".zip", dir.stored("1-项目资料.zip")), sorted(whole.clone()));
    waft.says("done 1");

    // Several files as one 7z, named after the folder they are in.
    let other = dir.file("项目资料/b.txt", b"b");
    dir.send("7z", &[&report, &other]);
    assert_eq!(waft.says("letter 2"), r#"files ["项目资料.7z"] says []"#);
    assert_eq!(waft.says("again 2"), r#"["项目资料.7z"]"#);
    let names: Vec<_> = unpacked(".7z", dir.stored("2-项目资料.7z")).into_iter().map(|(n, _)| n).collect();
    assert_eq!(names, ["b.txt", "报告 1.txt"]);
    waft.says("done 2");

    // As they are, and a folder, which can't be, as a ZIP of its own.
    dir.send("attach", &[&other, &folder]);
    assert_eq!(waft.says("letter 3"), r#"files ["b.txt", "项目资料.zip"] says []"#);
    waft.says("done 3");
    assert_eq!(dir.stored("3-b.txt"), b"b");

    // Too large even packed, and a file that is gone: the letter says so and has nothing.
    let large = dir.file("large.bin", &noise(21 * 1024 * 1024));
    dir.send("zip", &[&large]);
    assert_eq!(waft.says("letter 4"), r#"files [] says ["large.zip 压缩后仍超过 20 MB，没有添加"]"#);
    waft.says("done 4");
    dir.send("zip", &[&other, &dir.0.join("没有了.txt")]);
    let says = waft.says("letter 5");
    assert!(says.starts_with("files []") && says.contains("无法读取 没有了.txt，附件没有添加"), "{says}");

    // While the app is locked no letter shows, until it is unlocked.
    waft.says("locked");
    dir.send("zip", &[&other]);
    assert_eq!(waft.says("waits"), "true letters 0");
    assert_eq!(waft.says("letter 6"), r#"files ["b.zip"] says []"#);
    waft.says("done 6");
}

fn sorted(mut files: Vec<(String, Vec<u8>)>) -> Vec<(String, Vec<u8>)> {
    files.sort();
    files
}

#[test]
fn a_start_with_files_opens_the_letter_itself() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Folder::new("own");
    let file = dir.file("a b.txt", b"1");
    let mut waft = Waft::start(dir.waft("system-send-files:1").args(["--send", "zip"]).arg(&file));
    assert_eq!(waft.says("letter 1"), r#"files ["a b.zip"] says []"#);
    waft.says("done 1");
    assert_eq!(unpacked(".zip", dir.stored("1-a b.zip")), [("a b.txt".to_owned(), b"1".to_vec())]);
}

/// The entries as Explorer shows and starts them, on a selection of more than the fifteen files
/// it gives a plain command one by one.
#[cfg(target_os = "windows")]
#[test]
fn explorers_menu_opens_letters_with_the_whole_selection() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Folder::new("explorer");
    let mut paths: Vec<PathBuf> = (0..20).map(|i| dir.file(&format!("资料/{i:02}.txt"), &[i])).collect();
    dir.file("资料/文件夹/x.txt", b"x");
    paths.push(dir.0.join("资料").join("文件夹"));
    let mut waft = Waft::start(dir.waft("system-explorer-menu:2").env("WAFT_SYSTEM_EXPLORER_MENU", "1"));
    assert_eq!(waft.says("menu on"), "Ok(())");
    waft.says("ready");
    explorer::choose(&paths, "用 Waft Native 发送", &["作为附件", "压缩为 ZIP", "压缩为 7z"], 1);
    assert_eq!(waft.says("letter 1"), r#"files ["资料.zip"] says []"#);
    waft.says("done 1");
    assert_eq!(unpacked(".zip", dir.stored("1-资料.zip")).len(), 21);
    explorer::choose(&paths, "用 Waft Native 发送", &["作为附件", "压缩为 ZIP", "压缩为 7z"], 2);
    assert_eq!(waft.says("letter 2"), r#"files ["资料.7z"] says []"#);
    waft.says("done 2");
    assert_eq!(unpacked(".7z", dir.stored("2-资料.7z")).len(), 21);
    // Off: nothing of it is left.
    assert_eq!(waft.says("menu off"), "Ok(())");
    let classes = windows_registry::CURRENT_USER.open(r"Software\Classes").unwrap();
    assert!(classes.open(r"AllFilesystemObjects\shell\app.waft.native.send").is_err());
    assert!(classes.open(r"CLSID\{2FC04982-60EC-47CF-B768-3B475D8C60F0}").is_err());
}

#[cfg(target_os = "windows")]
mod explorer {
    use std::path::PathBuf;

    use windows::core::{Interface as _, HSTRING, PCSTR};
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::System::Com::{CoTaskMemFree, IBindCtx};
    use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
    use windows::Win32::UI::Shell::Common::ITEMIDLIST;
    use windows::Win32::UI::Shell::{
        BHID_SFUIObject, IContextMenu, IContextMenu3, SHCreateShellItemArrayFromIDLists, SHParseDisplayName, CMF_NORMAL, CMINVOKECOMMANDINFO,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreatePopupMenu, DestroyMenu, GetMenuDefaultItem, GetMenuItemCount, GetMenuItemID, GetMenuStringW, GetSubMenu, GMDI_USEDISABLED, HMENU, MF_BYPOSITION, SW_SHOWNORMAL, WM_INITMENUPOPUP,
    };

    const FIRST: u32 = 1;
    const CMIC_MASK_NOASYNC: u32 = 0x100;

    fn labels(menu: HMENU) -> Vec<String> {
        let count = unsafe { GetMenuItemCount(Some(menu)) };
        (0..count.max(0))
            .map(|i| {
                let mut text = [0u16; 256];
                let len = unsafe { GetMenuStringW(menu, i as u32, Some(&mut text), MF_BYPOSITION) };
                String::from_utf16_lossy(&text[..len.max(0) as usize])
            })
            .collect()
    }

    /// Opens the menu Explorer has for `paths`, checks the submenu `title` lists `entries`, and
    /// chooses the `at`th.
    pub fn choose(paths: &[PathBuf], title: &str, entries: &[&str], at: i32) {
        unsafe {
            OleInitialize(None).unwrap();
            let ids: Vec<*mut ITEMIDLIST> = paths
                .iter()
                .map(|path| {
                    let mut id = std::ptr::null_mut();
                    SHParseDisplayName(&HSTRING::from(path.as_os_str()), None::<&IBindCtx>, &mut id, 0, None).unwrap();
                    id
                })
                .collect();
            let items: Vec<*const ITEMIDLIST> = ids.iter().map(|id| id.cast_const()).collect();
            let selection = SHCreateShellItemArrayFromIDLists(&items).unwrap();
            let context: IContextMenu = selection.BindToHandler(None::<&IBindCtx>, &BHID_SFUIObject).unwrap();
            let menu = CreatePopupMenu().unwrap();
            context.QueryContextMenu(menu, 0, FIRST, 0x7fff, CMF_NORMAL).ok().unwrap();
            let shown = labels(menu);
            let place = shown.iter().position(|l| l == title).unwrap_or_else(|| panic!("no `{title}` in {shown:?}")) as i32;
            // A folder and files have no common 打开: Explorer would take the first item.
            assert_ne!(GetMenuDefaultItem(menu, 1, GMDI_USEDISABLED), place as u32, "`{title}` is the default");
            let submenu = GetSubMenu(menu, place);
            assert!(!submenu.is_invalid(), "`{title}` has no submenu");
            // Its entries are made when it is about to open.
            if let Ok(context) = context.cast::<IContextMenu3>() {
                let _ = context.HandleMenuMsg2(WM_INITMENUPOPUP, WPARAM(submenu.0 as usize), LPARAM(place as isize), None);
            }
            assert_eq!(labels(submenu), entries);
            let id = GetMenuItemID(submenu, at);
            let command = CMINVOKECOMMANDINFO {
                cbSize: size_of::<CMINVOKECOMMANDINFO>() as u32,
                // Done when this returns: the selection lives on this thread, which has no
                // message loop to answer for it later as Explorer's has.
                fMask: CMIC_MASK_NOASYNC,
                hwnd: HWND::default(),
                lpVerb: PCSTR((id - FIRST) as usize as *const u8),
                nShow: SW_SHOWNORMAL.0,
                ..Default::default()
            };
            context.InvokeCommand(&command).unwrap();
            let _ = DestroyMenu(menu);
            drop((context, selection));
            for id in ids {
                CoTaskMemFree(Some(id as *const _));
            }
            OleUninitialize();
        }
    }
}
