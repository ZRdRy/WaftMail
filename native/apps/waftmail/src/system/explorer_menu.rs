//! 用 Waft 发送 in the menu Explorer opens on files and folders (Windows, #145): 作为附件,
//! 压缩为 ZIP and 压缩为 7z, each opening a new letter with what was selected (send_files.rs).
//! Off until it is turned on in Settings › 通用.
//!
//! The menu is three keys under the user's own `Software\Classes`, so it needs no
//! administrator and no part of Waft runs inside Explorer. On Windows 11 it is in 显示更多选项:
//! the short menu there takes entries from packaged, signed extensions, and the default one.
//!
//! It must not become the default. For a selection without a common 打开 (a folder and a file)
//! Explorer takes the first item, which would be this one: Enter would choose it, and Windows
//! 11 would show it in the short menu, where its submenu opens empty (seen on build 26100). A
//! separator before it keeps it from being the first; `NeverDefault` alone does not.
//!
//! An entry started as a plain command would start Waft once for every selected file. These
//! name a class instead (`DelegateExecute`), which Explorer starts once
//! (`waft --shell-send zip -Embedding`) and gives the whole selection
//! ([`take_selection`]); that start then goes on as `--send zip FILES…` does.
//!
//! The keys are the only record of the switch: they are there or not. They are written again
//! at every start, for an app that moved or another language; the uninstaller removes them
//! (scripts/package/nsis/installer.nsi).

// Elsewhere only the tests read what the menu is made of.
#![cfg_attr(not(target_os = "windows"), allow(dead_code))]

use std::path::Path;

use gpui::App;
use waftmail_core::models::AppSettings;

use super::System;
use crate::compose::SendFormat;
use crate::i18n::Lang;

/// The entries, in their order, and the class each one names. The classes are this build's
/// own: a test copy's menu never starts the installed app.
const ENTRIES: [(SendFormat, &str, &str); 3] = if crate::identity::PRODUCTION_BUILD {
    [
        (SendFormat::Attach, "作为附件", "{C0E6C7F6-9AC2-4F1C-B45D-055502AA21EA}"),
        (SendFormat::Zip, "压缩为 ZIP", "{C0E1386E-E7EB-407D-9C53-D480A84FA716}"),
        (SendFormat::SevenZ, "压缩为 7z", "{64D07977-0A72-475D-BE05-AB38187934FA}"),
    ]
} else {
    [
        (SendFormat::Attach, "作为附件", "{8F8C5487-BA7B-4DE4-A014-BEB1D0E389A8}"),
        (SendFormat::Zip, "压缩为 ZIP", "{2FC04982-60EC-47CF-B768-3B475D8C60F0}"),
        (SendFormat::SevenZ, "压缩为 7z", "{C9A1DAFD-1E71-46C2-874B-916F09715E61}"),
    ]
};

const CLASSES: &str = r"Software\Classes";

/// The menu's own key; everything else hangs from it or is named in it.
fn menu_key(identifier: &str) -> String {
    format!(r"{CLASSES}\AllFilesystemObjects\shell\{identifier}.send")
}

fn class_key(class: &str) -> String {
    format!(r"{CLASSES}\CLSID\{class}")
}

/// Every value of the menu, as (key, name, text), a key before what is under it. The menu's own
/// key comes last: until it is there nothing shows.
fn values(identifier: &str, product: &str, exe: &str, data_dir: Option<&str>, lang: Lang) -> Vec<(String, &'static str, String)> {
    let menu = menu_key(identifier);
    let mut out = Vec::new();
    for (i, (format, label, class)) in ENTRIES.into_iter().enumerate() {
        // `ServerExecutable` names the program apart from its arguments, whatever is in its path.
        let server = format!(r"{}\LocalServer32", class_key(class));
        let own_data = data_dir.map(|dir| format!(" --data-dir \"{dir}\"")).unwrap_or_default();
        out.push((class_key(class), "", format!("{product} ({})", format.name())));
        out.push((server.clone(), "", format!("\"{exe}\"{own_data} --shell-send {}", format.name())));
        out.push((server, "ServerExecutable", exe.to_owned()));
        // The entries are listed in the order of their keys' names.
        let entry = format!(r"{menu}\shell\{}{}", i + 1, format.name());
        out.push((entry.clone(), "MUIVerb", lang.t(label)));
        out.push((entry.clone(), "MultiSelectModel", "Player".into()));
        out.push((format!(r"{entry}\command"), "DelegateExecute", class.to_owned()));
    }
    out.push((menu.clone(), "MUIVerb", lang.tf("用 {0} 发送", &[product])));
    out.push((menu.clone(), "Icon", format!("{exe},0")));
    out.push((menu.clone(), "MultiSelectModel", "Player".into()));
    out.push((menu.clone(), "SeparatorBefore", String::new()));
    out.push((menu.clone(), "NeverDefault", String::new()));
    // Empty, it makes the entries under `shell` a submenu.
    out.push((menu, "SubCommands", String::new()));
    out
}

/// At start: whether the menu is on, written again if so. `None`: this copy has no such menu.
#[cfg(target_os = "windows")]
pub fn refresh(data_dir: Option<&Path>, settings: &AppSettings) -> Option<bool> {
    let exe = std::env::current_exe().ok()?;
    let ours = match std::env::var("WAFT_SYSTEM_EXPLORER_MENU").as_deref() {
        Ok("1") => true,
        Ok("0") => false,
        _ => crate::identity::installed_copy(&exe),
    };
    if !ours || data_dir.is_none() {
        return None;
    }
    let on = windows_registry::CURRENT_USER.open(menu_key(crate::identity::IDENTIFIER)).is_ok();
    if on {
        if let Err(e) = write(true, data_dir, settings) {
            eprintln!("[waftmail-native] could not write Explorer's menu again: {e}");
        }
    }
    Some(on)
}

#[cfg(not(target_os = "windows"))]
pub fn refresh(_: Option<&Path>, _: &AppSettings) -> Option<bool> {
    None
}

/// The switch in Settings.
pub fn set(on: bool, cx: &mut App) -> Result<(), String> {
    let Some(system) = super::system_mut(cx).filter(|s| s.explorer_menu.is_some()) else { return Ok(()) };
    write(on, system.core.as_ref().map(|c| c.data_dir()), &system.settings)?;
    system.explorer_menu = Some(on);
    Ok(())
}

/// The interface language changed: the menu's words too.
pub fn relabel(system: &System) {
    if system.explorer_menu == Some(true) {
        if let Err(e) = write(true, system.core.as_ref().map(|c| c.data_dir()), &system.settings) {
            eprintln!("[waftmail-native] could not write Explorer's menu again: {e}");
        }
    }
}

#[cfg(target_os = "windows")]
fn write(on: bool, data_dir: Option<&Path>, settings: &AppSettings) -> Result<(), String> {
    use windows_registry::CURRENT_USER;
    let identifier = crate::identity::IDENTIFIER;
    let remove = |key: String| match CURRENT_USER.open(&key) {
        Ok(_) => CURRENT_USER.remove_tree(&key),
        Err(_) => Ok(()),
    };
    let done = if on {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let own_data = data_dir.filter(|dir| !crate::identity::is_default_data_dir(dir)).map(|dir| dir.to_string_lossy().into_owned());
        let lang = Lang::parse(crate::app::settings::values::ui_language(&settings.language));
        values(identifier, crate::identity::PRODUCT_NAME, &exe.to_string_lossy(), own_data.as_deref(), lang)
            .into_iter()
            .try_for_each(|(key, name, text)| CURRENT_USER.create(key)?.set_string(name, text))
    } else {
        // The menu first: what is left if the rest fails shows nowhere.
        std::iter::once(menu_key(identifier)).chain(ENTRIES.map(|(_, _, class)| class_key(class))).try_for_each(remove)
    };
    done.map_err(|e| e.message())
}

/// Elsewhere the switch only shows in demos.
#[cfg(not(target_os = "windows"))]
fn write(_: bool, _: Option<&Path>, settings: &AppSettings) -> Result<(), String> {
    let _ = settings;
    Ok(())
}

/// The files Explorer selected, when this start is for one of the entries: `None` for any
/// other start, `Some(None)` when Explorer then gave it nothing.
#[cfg(target_os = "windows")]
pub fn take_selection(args: &mut Vec<std::ffi::OsString>) -> Option<Option<super::send_files::SendFiles>> {
    let at = args.iter().position(|a| a == "--shell-send")?;
    // With what COM adds after it (`-Embedding`).
    let format = args.split_off(at).get(1).and_then(|f| SendFormat::parse(f.to_str()?));
    let class = ENTRIES.iter().find(|(f, _, _)| Some(*f) == format).map(|(_, _, class)| *class);
    let paths = class.and_then(|class| {
        com::selection(class).inspect_err(|e| eprintln!("[waftmail-native] Explorer's selection did not arrive: {e}")).ok()
    });
    let files = format.zip(paths).filter(|(_, paths)| !paths.is_empty());
    Some(files.map(|(format, paths)| super::send_files::SendFiles { format, paths }))
}

/// The class behind an entry: made once, given the selection, told to go.
#[cfg(target_os = "windows")]
mod com {
    use std::cell::RefCell;
    use std::ffi::c_void;
    use std::path::PathBuf;
    use std::rc::Rc;

    use windows::core::{implement, IUnknown, Interface, Ref, Result, BOOL, GUID, PCWSTR};
    use windows::Win32::Foundation::{CLASS_E_NOAGGREGATION, E_NOTIMPL, E_POINTER, E_UNEXPECTED, POINT};
    use windows::Win32::System::Com::{
        CoInitializeEx, CoRegisterClassObject, CoRevokeClassObject, CoTaskMemFree, CoUninitialize, IClassFactory, IClassFactory_Impl,
        CLSCTX_LOCAL_SERVER, COINIT_APARTMENTTHREADED, REGCLS_SINGLEUSE,
    };
    use windows::Win32::UI::Shell::{
        IExecuteCommand, IExecuteCommand_Impl, IObjectWithSelection, IObjectWithSelection_Impl, IShellItemArray, SIGDN_FILESYSPATH,
    };
    use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, GetMessageW, KillTimer, PostQuitMessage, SetTimer, TranslateMessage, MSG, WM_TIMER};

    /// Explorer has long asked by then, or never will.
    const WAIT_MS: u32 = 60_000;

    type Paths = Rc<RefCell<Vec<PathBuf>>>;

    // Neither is agile, which `implement` makes them unless told: calls from Explorer then come
    // through the loop in `serve`, on its thread, and not on one of COM's own, where the
    // `WM_QUIT` of `Execute` would go to a queue nobody reads.
    #[implement(IClassFactory, Agile = false)]
    struct Factory(Paths);

    impl IClassFactory_Impl for Factory_Impl {
        fn CreateInstance(&self, outer: Ref<IUnknown>, iid: *const GUID, object: *mut *mut c_void) -> Result<()> {
            if outer.is_some() {
                return Err(CLASS_E_NOAGGREGATION.into());
            }
            let command: IUnknown = Command { selection: RefCell::new(None), paths: self.0.clone() }.into();
            unsafe { command.query(iid, object).ok() }
        }

        fn LockServer(&self, _: BOOL) -> Result<()> {
            Ok(())
        }
    }

    #[implement(IExecuteCommand, IObjectWithSelection, Agile = false)]
    struct Command {
        selection: RefCell<Option<IShellItemArray>>,
        paths: Paths,
    }

    impl IObjectWithSelection_Impl for Command_Impl {
        fn SetSelection(&self, items: Ref<IShellItemArray>) -> Result<()> {
            *self.selection.borrow_mut() = items.cloned();
            Ok(())
        }

        fn GetSelection(&self, iid: *const GUID, object: *mut *mut c_void) -> Result<()> {
            if object.is_null() {
                return Err(E_POINTER.into());
            }
            unsafe { *object = std::ptr::null_mut() };
            match &*self.selection.borrow() {
                Some(items) => unsafe { items.query(iid, object).ok() },
                None => Err(E_NOTIMPL.into()),
            }
        }
    }

    impl IExecuteCommand_Impl for Command_Impl {
        fn SetKeyState(&self, _: u32) -> Result<()> {
            Ok(())
        }

        fn SetParameters(&self, _: &PCWSTR) -> Result<()> {
            Ok(())
        }

        fn SetPosition(&self, _: &POINT) -> Result<()> {
            Ok(())
        }

        fn SetShowWindow(&self, _: i32) -> Result<()> {
            Ok(())
        }

        fn SetNoShowUI(&self, _: BOOL) -> Result<()> {
            Ok(())
        }

        fn SetDirectory(&self, _: &PCWSTR) -> Result<()> {
            Ok(())
        }

        /// Reads the selection while Explorer waits (a moment), then lets this start go on.
        fn Execute(&self) -> Result<()> {
            let items = self.selection.borrow_mut().take();
            let paths = items.ok_or(E_UNEXPECTED).map_err(Into::into).and_then(|items| paths_of(&items));
            // After the calls back to Explorer, which run a message loop of their own.
            unsafe { PostQuitMessage(0) };
            *self.paths.borrow_mut() = paths?;
            Ok(())
        }
    }

    fn paths_of(items: &IShellItemArray) -> Result<Vec<PathBuf>> {
        use std::os::windows::ffi::OsStringExt;
        let count = unsafe { items.GetCount()? };
        (0..count)
            .map(|i| unsafe {
                let name = items.GetItemAt(i)?.GetDisplayName(SIGDN_FILESYSPATH)?;
                let path = std::ffi::OsString::from_wide(name.as_wide());
                CoTaskMemFree(Some(name.0 as *const c_void));
                Ok(PathBuf::from(path))
            })
            .collect()
    }

    /// Serves `class` until Explorer has used it, and gives the paths it selected.
    pub fn selection(class: &str) -> Result<Vec<PathBuf>> {
        let class = GUID::try_from(class.trim_matches(['{', '}']))?;
        let paths = Paths::default();
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
            let served = serve(&class, &paths);
            // The app starts the way it always does, on a thread COM knows nothing of.
            CoUninitialize();
            served?;
        }
        Ok(paths.take())
    }

    unsafe fn serve(class: &GUID, paths: &Paths) -> Result<()> {
        unsafe {
            let factory: IClassFactory = Factory(paths.clone()).into();
            let registered = CoRegisterClassObject(class, &factory, CLSCTX_LOCAL_SERVER, REGCLS_SINGLEUSE)?;
            let timer = SetTimer(None, 0, WAIT_MS, None);
            let mut message = MSG::default();
            // Until WM_QUIT, which `Execute` posts.
            while GetMessageW(&mut message, None, 0, 0).0 > 0 {
                if message.message == WM_TIMER && message.hwnd.is_invalid() && message.wParam.0 == timer {
                    break;
                }
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
            let _ = KillTimer(None, timer);
            CoRevokeClassObject(registered)
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use windows::Win32::System::Com::IAgileObject;

        #[test]
        fn explorer_reaches_the_objects_on_the_thread_that_waits() {
            let factory: IClassFactory = Factory(Paths::default()).into();
            assert!(factory.cast::<IAgileObject>().is_err());
            let command: IUnknown = unsafe { factory.CreateInstance(None) }.unwrap();
            assert!(command.cast::<IExecuteCommand>().is_ok() && command.cast::<IObjectWithSelection>().is_ok());
            assert!(command.cast::<IAgileObject>().is_err());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_names_a_class_that_starts_this_program() {
        let exe = r"C:\Program Files\Waft\waftmail-native.exe";
        let all = values("app.waft.native", "Waft Native", exe, None, Lang::ZhCn);
        let get = |key: &str, name: &str| {
            let found: Vec<_> = all.iter().filter(|(k, n, _)| k == key && *n == name).collect();
            assert_eq!(found.len(), 1, "{key} {name}");
            found[0].2.as_str()
        };
        let menu = r"Software\Classes\AllFilesystemObjects\shell\app.waft.native.send";
        assert_eq!(get(menu, "MUIVerb"), "用 Waft Native 发送");
        assert_eq!(get(menu, "SubCommands"), "");
        assert_eq!((get(menu, "SeparatorBefore"), get(menu, "NeverDefault")), ("", ""));
        assert_eq!(get(menu, "Icon"), format!("{exe},0"));
        assert_eq!(all.last().unwrap().0, menu);
        for (i, (format, label)) in [("attach", "作为附件"), ("zip", "压缩为 ZIP"), ("7z", "压缩为 7z")].into_iter().enumerate() {
            let entry = format!(r"{menu}\shell\{}{format}", i + 1);
            assert_eq!(get(&entry, "MUIVerb"), label);
            // More than 15 files at once.
            assert_eq!(get(&entry, "MultiSelectModel"), "Player");
            let class = get(&format!(r"{entry}\command"), "DelegateExecute");
            let server = format!(r"Software\Classes\CLSID\{class}\LocalServer32");
            assert_eq!(get(&server, ""), format!("\"{exe}\" --shell-send {format}"));
            assert_eq!(get(&server, "ServerExecutable"), exe);
        }
        // Only the user's own classes are written.
        assert!(all.iter().all(|(key, _, _)| key.starts_with(r"Software\Classes\")));
    }

    #[test]
    fn a_copy_with_its_own_data_keeps_to_it() {
        let all = values("app.waft.native", "Waft Native", "w.exe", Some(r"D:\my mail"), Lang::En);
        let commands: Vec<_> = all.iter().filter(|(k, n, _)| k.ends_with("LocalServer32") && n.is_empty()).map(|(_, _, v)| v.as_str()).collect();
        assert_eq!(commands[1], r#""w.exe" --data-dir "D:\my mail" --shell-send zip"#);
        assert!(all.iter().any(|(_, n, v)| *n == "MUIVerb" && v == "Send with Waft Native"));
    }

    #[test]
    fn every_entry_has_a_class_of_its_own() {
        let classes: std::collections::HashSet<_> = ENTRIES.iter().map(|(_, _, class)| class).collect();
        assert_eq!(classes.len(), 3);
        assert!(ENTRIES.iter().all(|(_, _, c)| c.len() == 38 && c.starts_with('{') && c.ends_with('}')));
    }
}
