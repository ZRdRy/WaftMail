//! 在访达中显示 / 在资源管理器中显示 / 在文件管理器中显示: plugin-opener's
//! `revealItemInDir(paths)`, which selects every saved file at once:
//!
//! - macOS: `NSWorkspace activateFileViewerSelectingURLs:` with all of them;
//! - Windows: `SHOpenFolderAndSelectItems` once per folder, with the folder's files;
//! - Linux: the file manager's `org.freedesktop.FileManager1.ShowItems` with every file's URI.
//!
//! When that fails, the folder of the first file is opened with it selected, as GPUI reveals
//! one item (the OpenURI portal on Linux, Explorer on Windows).

use std::path::{Path, PathBuf};

use super::captured;

/// Shows `paths` selected in the system's file viewer, unless recording.
pub(crate) fn reveal(paths: &[PathBuf], cx: &mut gpui::App) {
    let list = paths.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(" | ");
    if paths.is_empty() || captured(format!("reveal: {list}")) {
        return;
    }
    #[cfg(target_os = "macos")]
    if paths.len() > 1 && macos::select_in_finder(paths) {
        return;
    }
    #[cfg(any(windows, target_os = "linux", target_os = "freebsd"))]
    {
        let paths: Vec<PathBuf> = paths.iter().map(|p| absolute(p)).collect();
        let first = paths[0].clone();
        let (done, shown) = futures::channel::oneshot::channel();
        // Its own thread: COM (Windows) and the session bus (Linux) may take a while, and a COM
        // apartment is set up only there.
        let started = std::thread::Builder::new()
            .name("reveal-items".into())
            .spawn(move || {
                let _ = done.send(select_all(&paths));
            })
            .is_ok();
        if started {
            cx.spawn(async move |cx| {
                if !shown.await.unwrap_or(false) {
                    cx.update(|cx| cx.reveal_path(&first));
                }
            })
            .detach();
            return;
        }
    }
    cx.reveal_path(&paths[0]);
}

/// plugin-opener's `canonicalize` (an absolute path; the shell and file managers want one).
#[cfg_attr(not(any(windows, target_os = "linux", target_os = "freebsd")), allow(dead_code))]
fn absolute(path: &Path) -> PathBuf {
    std::fs::canonicalize(path)
        .map(|p| simplified(&p))
        .or_else(|_| std::path::absolute(path))
        .unwrap_or_else(|_| path.to_path_buf())
}

/// `\\?\C:\…` from `canonicalize` on Windows as `C:\…` (dunce's `simplified`), which the shell
/// takes; other paths as they are.
#[cfg_attr(not(any(windows, target_os = "linux", target_os = "freebsd")), allow(dead_code))]
fn simplified(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') && !rest.contains(r"\\?") => PathBuf::from(rest),
        _ => path.to_path_buf(),
    }
}

/// The files grouped by their folder, in the order first seen (`SHOpenFolderAndSelectItems`
/// selects files of one folder at a time).
#[cfg_attr(not(windows), allow(dead_code))]
fn by_folder(paths: &[PathBuf]) -> Vec<(PathBuf, Vec<PathBuf>)> {
    let mut groups: Vec<(PathBuf, Vec<PathBuf>)> = Vec::new();
    for path in paths {
        let Some(parent) = path.parent() else { continue };
        match groups.iter_mut().find(|(folder, _)| folder == parent) {
            Some((_, files)) => files.push(path.clone()),
            None => groups.push((parent.to_path_buf(), vec![path.clone()])),
        }
    }
    groups
}

/// The `file://` URIs of `paths`, which `ShowItems` takes.
#[cfg_attr(not(any(target_os = "linux", target_os = "freebsd")), allow(dead_code))]
fn file_uris(paths: &[PathBuf]) -> Option<Vec<String>> {
    paths.iter().map(|p| url::Url::from_file_path(p).ok().map(String::from)).collect()
}

#[cfg(windows)]
fn select_all(paths: &[PathBuf]) -> bool {
    use windows::core::HSTRING;
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
    use windows::Win32::UI::Shell::Common::ITEMIDLIST;
    use windows::Win32::UI::Shell::{ILCreateFromPathW, ILFree, SHOpenFolderAndSelectItems};

    /// An item ID list from `ILCreateFromPathW`, freed with `ILFree`.
    struct Pidl(*mut ITEMIDLIST);
    impl Pidl {
        fn new(path: &Path) -> Option<Pidl> {
            let pidl = unsafe { ILCreateFromPathW(&HSTRING::from(path)) };
            (!pidl.is_null()).then_some(Pidl(pidl))
        }
    }
    impl Drop for Pidl {
        fn drop(&mut self) {
            unsafe { ILFree(Some(self.0)) };
        }
    }

    let initialized = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.is_ok();
    let mut shown = true;
    for (folder, files) in by_folder(paths) {
        let (Some(folder), Some(files)) = (Pidl::new(&folder), files.iter().map(|f| Pidl::new(f)).collect::<Option<Vec<_>>>()) else {
            shown = false;
            continue;
        };
        let items: Vec<*const ITEMIDLIST> = files.iter().map(|f| f.0 as *const ITEMIDLIST).collect();
        if let Err(error) = unsafe { SHOpenFolderAndSelectItems(folder.0, Some(&items), 0) } {
            eprintln!("[waftmail] SHOpenFolderAndSelectItems: {error}");
            shown = false;
        }
    }
    if initialized {
        unsafe { CoUninitialize() };
    }
    shown
}

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
fn select_all(paths: &[PathBuf]) -> bool {
    let Some(uris) = file_uris(paths) else { return false };
    futures::executor::block_on(async move {
        let connection = zbus::Connection::session().await?;
        connection
            .call_method(
                Some("org.freedesktop.FileManager1"),
                "/org/freedesktop/FileManager1",
                Some("org.freedesktop.FileManager1"),
                "ShowItems",
                &(uris, ""),
            )
            .await
            .map(|_| ())
    })
    .inspect_err(|error: &zbus::Error| eprintln!("[waftmail] FileManager1.ShowItems: {error}"))
    .is_ok()
}

#[cfg(target_os = "macos")]
mod macos {
    //! `[[NSWorkspace sharedWorkspace] activateFileViewerSelectingURLs:]`, as plugin-opener's
    //! `revealItemInDir` selects several files at once. AppKit is linked by build.rs.
    use std::ffi::{c_char, c_void, CString};
    use std::path::PathBuf;

    type Id = *mut c_void;

    unsafe extern "C" {
        fn objc_getClass(name: *const c_char) -> Id;
        fn sel_registerName(name: *const c_char) -> Id;
        fn objc_msgSend();
    }

    fn class(name: &str) -> Id {
        let name = CString::new(name).unwrap();
        unsafe { objc_getClass(name.as_ptr()) }
    }

    fn sel(name: &str) -> Id {
        let name = CString::new(name).unwrap();
        unsafe { sel_registerName(name.as_ptr()) }
    }

    pub(super) fn select_in_finder(paths: &[PathBuf]) -> bool {
        unsafe {
            let send_str: unsafe extern "C" fn(Id, Id, *const c_char) -> Id = std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
            let send_id: unsafe extern "C" fn(Id, Id, Id) -> Id = std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
            let send: unsafe extern "C" fn(Id, Id) -> Id = std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
            let send_array: unsafe extern "C" fn(Id, Id, *const Id, usize) -> Id =
                std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
            let (ns_string, ns_url, ns_array, workspace) = (class("NSString"), class("NSURL"), class("NSArray"), class("NSWorkspace"));
            if [ns_string, ns_url, ns_array, workspace].iter().any(|c| c.is_null()) {
                return false;
            }
            let mut urls = Vec::new();
            for path in paths {
                let Ok(c) = CString::new(path.to_string_lossy().as_bytes()) else { return false };
                let string = send_str(ns_string, sel("stringWithUTF8String:"), c.as_ptr());
                let url = send_id(ns_url, sel("fileURLWithPath:"), string);
                if url.is_null() {
                    return false;
                }
                urls.push(url);
            }
            let array = send_array(ns_array, sel("arrayWithObjects:count:"), urls.as_ptr(), urls.len());
            let shared = send(workspace, sel("sharedWorkspace"));
            send_id(shared, sel("activateFileViewerSelectingURLs:"), array);
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_selected_folder_by_folder_in_the_order_saved() {
        let p = |s: &str| PathBuf::from(s);
        let groups = by_folder(&[p("/d/a.pdf"), p("/e/b.png"), p("/d/c.txt")]);
        assert_eq!(groups, vec![(p("/d"), vec![p("/d/a.pdf"), p("/d/c.txt")]), (p("/e"), vec![p("/e/b.png")])]);
    }

    #[test]
    fn the_file_manager_gets_a_file_uri_for_each_file() {
        let dir = std::env::temp_dir().join("waft reveal");
        let uris = file_uris(&[dir.join("报告 1.pdf"), dir.join("b#c.png")]).unwrap();
        assert_eq!(uris.len(), 2);
        assert!(uris[0].starts_with("file:///") && uris[0].ends_with("/waft%20reveal/%E6%8A%A5%E5%91%8A%201.pdf"), "{}", uris[0]);
        assert!(uris[1].ends_with("/b%23c.png"), "{}", uris[1]);
        assert_eq!(file_uris(&[PathBuf::from("relative.pdf")]), None);
    }

    #[test]
    fn verbatim_drive_paths_lose_their_prefix_as_the_shell_wants() {
        assert_eq!(simplified(Path::new(r"\\?\C:\Users\a\Downloads\x.pdf")), PathBuf::from(r"C:\Users\a\Downloads\x.pdf"));
        assert_eq!(simplified(Path::new(r"\\?\UNC\server\share\x.pdf")), PathBuf::from(r"\\?\UNC\server\share\x.pdf"));
        assert_eq!(simplified(Path::new("/tmp/x.pdf")), PathBuf::from("/tmp/x.pdf"));
    }
}
