//! 开机自动启动, as src-tauri/src/autostart.rs registers it: a LaunchAgent on the Mac
//! (`~/Library/LaunchAgents/<identifier>.plist`, RunAtLoad), an XDG autostart entry on Linux,
//! the `Run` key on Windows; with 启动时最小化到后台 it starts with `--minimized`. The files'
//! text is the desktop's (`waftmail_core::system::autostart`), with this client's identifier
//! and its `--data-dir`.
//!
//! An installed copy registers with the system, as the desktop app does. A build that runs
//! where cargo put it (any folder up from it holds cargo's `CACHEDIR.TAG`: development and
//! test runs, including the Settings e2e that turns the switch on, and the copies
//! scripts/e2e.sh runs) and, on the Mac, a binary outside an app bundle write the entry under
//! `<data-dir>/autostart-preview/` instead, so it can be checked and nothing is left
//! registered on the machine. `WAFT_SYSTEM_AUTOSTART=1` registers anyway, `=0` never does.

use std::path::{Path, PathBuf};

use waftmail_core::models::AppSettings;
use waftmail_core::system::autostart as desktop;

/// This client's identifier (its GPUI `app_id`): its own, or the desktop app's for the
/// production identity (identity.rs), whose entry then replaces the desktop's.
pub const IDENTIFIER: &str = crate::identity::IDENTIFIER;

/// Where the entry goes.
#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    pub identifier: String,
    pub exe: PathBuf,
    pub data_dir: Option<PathBuf>,
    /// The home folder (Mac), the config folder (Linux); unused on Windows.
    pub root: PathBuf,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Backend {
    /// The system's own login items.
    System(Target),
    /// The same entry written under `root`, nothing registered.
    Preview(Target),
    /// No data directory (the sample mailbox): nothing to start.
    Off,
}

impl Backend {
    pub fn for_run(data_dir: Option<&Path>) -> Backend {
        let Some(data_dir) = data_dir else { return Backend::Off };
        let Ok(exe) = std::env::current_exe() else { return Backend::Off };
        let target = |root: PathBuf| Target {
            identifier: IDENTIFIER.into(),
            exe: exe.clone(),
            // This build's own location starts without `--data-dir`, as the desktop's entry.
            data_dir: (!crate::identity::is_default_data_dir(data_dir)).then(|| data_dir.to_path_buf()),
            root,
        };
        let system = match std::env::var("WAFT_SYSTEM_AUTOSTART").as_deref() {
            Ok("1") => true,
            Ok("0") => false,
            _ => crate::identity::installed_copy(&exe),
        };
        if system {
            match system_root() {
                Some(root) => Backend::System(target(root)),
                None => Backend::Off,
            }
        } else {
            Backend::Preview(target(data_dir.join("autostart-preview")))
        }
    }

    /// `autostart::apply`: registers or removes the entry.
    pub fn apply(&self, enabled: bool, start_minimized: bool) -> Result<(), String> {
        match self {
            Backend::Off => Ok(()),
            #[cfg(target_os = "windows")]
            Backend::System(target) => windows_apply(target, enabled, start_minimized),
            #[cfg(not(target_os = "windows"))]
            Backend::System(target) => write_or_remove(&target.entry_path(), enabled, || target.content(start_minimized)),
            Backend::Preview(target) => write_or_remove(&target.entry_path(), enabled, || target.content(start_minimized)),
        }
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn target(&self) -> Option<&Target> {
        match self {
            Backend::System(t) | Backend::Preview(t) => Some(t),
            Backend::Off => None,
        }
    }
}

#[cfg(target_os = "macos")]
fn system_root() -> Option<PathBuf> {
    std::env::var_os("HOME").filter(|h| !h.is_empty()).map(PathBuf::from)
}

#[cfg(target_os = "linux")]
fn system_root() -> Option<PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").filter(|h| !h.is_empty()).map(|h| PathBuf::from(h).join(".config")))
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn system_root() -> Option<PathBuf> {
    Some(PathBuf::new())
}

fn write_or_remove(path: &Path, enabled: bool, content: impl FnOnce() -> String) -> Result<(), String> {
    if enabled {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("无法创建自启配置目录: {e}"))?;
        }
        std::fs::write(path, content()).map_err(|e| format!("无法写入自启配置文件: {e}"))
    } else {
        match std::fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("无法移除自启配置文件: {e}")),
        }
    }
}

fn escape_xml(value: &str) -> String {
    value.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&apos;")
}

fn quote_desktop_exec(value: &str) -> String {
    let mut out = String::from("\"");
    for ch in value.chars() {
        if matches!(ch, '"' | '`' | '$' | '\\') {
            out.push('\\');
        }
        out.push(ch);
    }
    out.push('"');
    out
}

impl Target {
    /// The entry's file (Mac and Linux, and every preview).
    pub fn entry_path(&self) -> PathBuf {
        if cfg!(target_os = "macos") {
            self.root.join("Library/LaunchAgents").join(format!("{}.plist", self.identifier))
        } else if cfg!(target_os = "linux") {
            self.root.join("autostart").join(format!("{}.desktop", self.identifier))
        } else {
            self.root.join(format!("{}.run", self.identifier))
        }
    }

    /// The entry: the desktop's text, then this client's `--data-dir`.
    pub fn content(&self, start_minimized: bool) -> String {
        let dir = self.data_dir.as_ref().map(|d| d.to_string_lossy().into_owned());
        if cfg!(target_os = "macos") {
            let plist = desktop::macos_launch_agent_plist(&self.identifier, &self.exe, start_minimized);
            let Some(dir) = dir else { return plist };
            let exe = format!("<string>{}</string>", escape_xml(&self.exe.to_string_lossy()));
            plist.replacen(
                &exe,
                &format!("{exe}\n        <string>--data-dir</string>\n        <string>{}</string>", escape_xml(&dir)),
                1,
            )
        } else if cfg!(target_os = "linux") {
            let entry = desktop::linux_desktop_entry(&self.exe, start_minimized);
            let Some(dir) = dir else { return entry };
            entry
                .lines()
                .map(|line| match line.strip_prefix("Exec=") {
                    Some(exec) => format!("Exec={exec} --data-dir {}\n", quote_desktop_exec(&dir)),
                    None => format!("{line}\n"),
                })
                .collect()
        } else {
            let command = desktop::windows_run_command(&self.exe, start_minimized);
            match dir {
                Some(dir) => format!("{command} --data-dir \"{dir}\""),
                None => command,
            }
        }
    }
}

/// The desktop's Windows `apply`: the `Run` value "Waft" (here this client's identifier, so
/// it never replaces the desktop app's).
#[cfg(target_os = "windows")]
fn windows_apply(target: &Target, enabled: bool, start_minimized: bool) -> Result<(), String> {
    const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
    if enabled {
        let key = windows_registry::CURRENT_USER.create(RUN_KEY).map_err(|e| format!("无法打开开机自启注册表项: {e}"))?;
        key.set_string(&target.identifier, target.content(start_minimized)).map_err(|e| format!("无法写入开机自启设置: {e}"))
    } else {
        if let Ok(key) = windows_registry::CURRENT_USER.options().read().write().open(RUN_KEY) {
            if let Err(err) = key.remove_value(&target.identifier) {
                if key.get_string(&target.identifier).is_ok() {
                    return Err(format!("无法取消开机自启设置: {err}"));
                }
            }
        }
        Ok(())
    }
}

/// The desktop's `save_settings`: when 开机自动启动 changes, or 启动时最小化到后台 changes while
/// it is on, the entry is written again before the settings are saved.
pub fn before_save(backend: &Backend, before: &AppSettings, after: &AppSettings) -> Result<(), String> {
    let changed = before.launch_at_login != after.launch_at_login
        || (after.launch_at_login && before.start_minimized != after.start_minimized);
    if changed {
        backend.apply(after.launch_at_login, after.start_minimized)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("waft-autostart-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn target(root: &Path) -> Target {
        Target {
            identifier: IDENTIFIER.into(),
            exe: PathBuf::from("/Applications/Waft & Co.app/Contents/MacOS/waftmail-native"),
            data_dir: Some(PathBuf::from("/Users/a/Waft data")),
            root: root.to_path_buf(),
        }
    }

    #[test]
    fn never_the_desktop_apps_entry() {
        assert!(!IDENTIFIER.starts_with("app.waftmail"));
    }

    // On Windows the system backend is the registry, never written by tests.
    #[cfg(not(target_os = "windows"))]
    #[test]
    fn the_switch_writes_and_removes_the_entry_in_a_fake_home() {
        let root = scratch("fake-home");
        let backend = Backend::System(target(&root));
        let path = backend.target().unwrap().entry_path();
        assert!(path.starts_with(&root));
        backend.apply(true, false).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        if cfg!(target_os = "macos") {
            assert_eq!(path, root.join("Library/LaunchAgents/app.waft.native.plist"));
            assert!(text.contains("<string>app.waft.native</string>"));
            assert!(text.contains("<string>/Applications/Waft &amp; Co.app/Contents/MacOS/waftmail-native</string>\n        <string>--data-dir</string>\n        <string>/Users/a/Waft data</string>"));
            assert!(text.contains("<key>RunAtLoad</key>\n    <true/>"));
            assert!(!text.contains("--minimized"));
        }
        // 启动时最小化到后台 adds the desktop's flag.
        backend.apply(true, true).unwrap();
        assert!(std::fs::read_to_string(&path).unwrap().contains("--minimized"));
        // Off removes it; removing what is not there is fine.
        backend.apply(false, true).unwrap();
        assert!(!path.exists());
        backend.apply(false, true).unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_entry_is_written_again_only_when_the_desktop_writes_it() {
        let root = scratch("before-save");
        let backend = Backend::Preview(target(&root));
        let path = backend.target().unwrap().entry_path();
        let off = AppSettings { launch_at_login: false, start_minimized: false, ..AppSettings::default() };
        // 启动时最小化到后台 alone, with 开机自动启动 off: nothing.
        before_save(&backend, &off, &AppSettings { start_minimized: true, ..off.clone() }).unwrap();
        assert!(!path.exists());
        let on = AppSettings { launch_at_login: true, ..off.clone() };
        before_save(&backend, &off, &on).unwrap();
        assert!(path.exists());
        before_save(&backend, &on, &AppSettings { start_minimized: true, ..on.clone() }).unwrap();
        assert!(std::fs::read_to_string(&path).unwrap().contains("--minimized"));
        before_save(&backend, &on, &off).unwrap();
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_failure_stops_the_save() {
        // The entry's folder is a file: it cannot be written, so the change is not saved.
        let root = scratch("blocked");
        std::fs::create_dir_all(root.parent().unwrap()).unwrap();
        std::fs::write(&root, "not a folder").unwrap();
        let backend = Backend::Preview(target(&root));
        let off = AppSettings { launch_at_login: false, ..AppSettings::default() };
        let err = before_save(&backend, &off, &AppSettings { launch_at_login: true, ..off.clone() }).unwrap_err();
        assert!(err.starts_with("无法创建自启配置目录"), "{err}");
        let _ = std::fs::remove_file(&root);
    }

    #[test]
    fn development_runs_never_touch_the_system() {
        if std::env::var("WAFT_SYSTEM_AUTOSTART").as_deref() == Ok("1") {
            return;
        }
        let data = scratch("data");
        match Backend::for_run(Some(&data)) {
            Backend::Preview(t) => assert!(t.entry_path().starts_with(data.join("autostart-preview"))),
            other => panic!("{other:?}"),
        }
        assert_eq!(Backend::for_run(None), Backend::Off);
    }

    #[test]
    fn an_installed_copy_registers_and_a_build_does_not() {
        let root = scratch("installed");
        let build = root.join("target");
        std::fs::create_dir_all(build.join("release")).unwrap();
        std::fs::write(build.join("CACHEDIR.TAG"), "Signature: 8a477f597d28d172789f06886806bc55").unwrap();
        assert!(!crate::identity::installed_copy(&build.join("release/waftmail-native")));
        assert!(!crate::identity::installed_copy(&build.join("e2e-jobs/1/Waft.app/Contents/MacOS/waftmail-native")));
        let app = if cfg!(target_os = "macos") { root.join("Applications/Waft.app/Contents/MacOS/waftmail-native") } else { root.join("bin/waftmail-native") };
        assert!(crate::identity::installed_copy(&app));
        if cfg!(target_os = "macos") {
            assert!(!crate::identity::installed_copy(&root.join("bin/waftmail-native")), "a bare binary on the Mac");
        }
        // This test runs where cargo built it.
        assert!(!crate::identity::installed_copy(&std::env::current_exe().unwrap()));
    }
}
