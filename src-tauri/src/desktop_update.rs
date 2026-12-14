use std::sync::Mutex;

static UPDATE_GATE: UpdateGate = UpdateGate(Mutex::new(UpdateState {
    active: 0,
    reserved: false,
}));

#[derive(Default)]
struct UpdateState {
    active: usize,
    reserved: bool,
}

struct UpdateGate(Mutex<UpdateState>);

pub(crate) struct UpdateActivity<'a> {
    gate: &'a UpdateGate,
}

impl Drop for UpdateActivity<'_> {
    fn drop(&mut self) {
        self.gate.0.lock().expect("update gate poisoned").active -= 1;
    }
}

impl UpdateGate {
    fn begin(&self) -> Option<UpdateActivity<'_>> {
        let mut state = self.0.lock().expect("update gate poisoned");
        if state.reserved {
            return None;
        }
        state.active += 1;
        Some(UpdateActivity { gate: self })
    }

    fn reserve(&self) -> bool {
        let mut state = self.0.lock().expect("update gate poisoned");
        if state.active != 0 || state.reserved {
            return false;
        }
        state.reserved = true;
        true
    }

    fn release(&self) {
        self.0.lock().expect("update gate poisoned").reserved = false;
    }
}

pub(crate) fn begin_activity() -> Result<UpdateActivity<'static>, String> {
    UPDATE_GATE
        .begin()
        .ok_or_else(|| "Waft 正在安装更新。".into())
}

#[tauri::command]
pub(crate) fn desktop_update_target(app: tauri::AppHandle) -> Option<&'static str> {
    let target = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => "darwin-aarch64",
        ("macos", "x86_64") => "darwin-x86_64",
        ("windows", "x86_64") => "windows-x86_64",
        _ => return None,
    };

    app.config()
        .plugins
        .0
        .get("updater")
        .and_then(|config| config.get("pubkey"))
        .and_then(serde_json::Value::as_str)
        .filter(|key| !key.trim().is_empty())
        .map(|_| target)
}

#[tauri::command]
pub(crate) fn reserve_desktop_update(app: tauri::AppHandle) -> Result<bool, String> {
    if desktop_update_target(app).is_none() {
        return Err("当前安装包未配置应用内更新。".into());
    }
    Ok(UPDATE_GATE.reserve())
}

#[tauri::command]
pub(crate) fn release_desktop_update() {
    UPDATE_GATE.release();
    crate::DELIVERY_CHANGED.notify_one();
}

/// The `.app` an executable runs from (`…/Waft.app/Contents/MacOS/Waft` → `…/Waft.app`).
fn app_bundle(executable: &std::path::Path) -> Option<&std::path::Path> {
    let macos = executable.parent()?;
    let contents = macos.parent()?;
    let named = |dir: &std::path::Path, name: &str| dir.file_name().is_some_and(|n| n == name);
    if !named(macos, "MacOS") || !named(contents, "Contents") {
        return None;
    }
    contents
        .parent()
        .filter(|bundle| bundle.extension().is_some_and(|ext| ext == "app"))
}

/// Waits for the process `$1` to end, then opens the app `$2` with the program `$3`.
///
/// The Dock ties its pinned tile to the running copy. A second copy started while the first
/// is still alive gets a tile of its own, which stays after the first has quit: the Dock
/// then shows Waft twice. So the installed app is opened only once this copy has gone. If
/// it has not gone after `$4` tenths of a second, the app is started as a new copy, which
/// is the only way to bring the installed version up next to a copy that will not quit.
///
/// Launch Services learns that a copy has quit a moment after its process has gone. An
/// `open` in that moment only activates the copy that is no longer there: it starts
/// nothing and reports no error. So the helper waits a moment, looks for a process running
/// from the bundle after each `open`, and asks again while there is none. Opening the
/// ordinary way never starts a second copy, so asking again is safe. Should five attempts
/// all start nothing, a new copy is started all the same: a second Dock tile is better than
/// an update that leaves Waft closed.
///
/// `ps` is asked in UTF-8. Without a locale, as an app opened from the Finder or the Dock
/// runs, it prints every byte outside ASCII escaped (`M-g…`): a bundle in a folder named,
/// say, 应用 would never be seen running, and would be started a second time.
#[cfg(target_os = "macos")]
const REOPEN_WHEN_GONE: &str = r#"n=0
while kill -0 "$1" 2>/dev/null; do
  if [ "$n" -ge "$4" ]; then exec "$3" -n "$2"; fi
  sleep 0.1
  n=$((n + 1))
done
sleep 0.3
n=0
while [ "$n" -lt 5 ]; do
  "$3" "$2"
  m=0
  while [ "$m" -lt 10 ]; do
    sleep 0.1
    if LC_ALL=en_US.UTF-8 ps -axo comm= | grep -qF "$2/Contents/MacOS/"; then exit 0; fi
    m=$((m + 1))
  done
  n=$((n + 1))
done
exec "$3" -n "$2""#;

/// How long the helper waits for this copy to quit, in tenths of a second.
#[cfg(target_os = "macos")]
const REOPEN_PATIENCE: u32 = 100;

/// The helper that reopens `bundle` after the process `pid` has ended. It runs in a process
/// group of its own, so it outlives the app that starts it.
#[cfg(target_os = "macos")]
fn reopen_when_gone(pid: u32, bundle: &std::path::Path, opener: &str, patience: u32) -> std::process::Command {
    use std::os::unix::process::CommandExt;
    let mut helper = std::process::Command::new("/bin/sh");
    helper
        .arg("-c")
        .arg(REOPEN_WHEN_GONE)
        .arg("waft-reopen")
        .arg(pid.to_string())
        .arg(bundle)
        .arg(opener)
        .arg(patience.to_string())
        .process_group(0)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    helper
}

/// Starts the version that was just installed and ends this one.
///
/// Tauri's restart reopens a macOS app with `open -g`, which keeps it in the background:
/// after "Restart to update" the new version was running, but behind whatever else was on
/// screen, and looked as if it had not reopened. Here a helper opens the installed app the
/// ordinary way, in front, as soon as this instance has quit. If the helper cannot be
/// started, Tauri's restart still brings the app back.
#[tauri::command]
pub(crate) fn restart_after_update(app: tauri::AppHandle) {
    #[cfg(target_os = "macos")]
    {
        use tauri::Manager;
        let waiting = tauri::process::current_binary(&app.env())
            .ok()
            .and_then(|executable| app_bundle(&executable).map(std::path::Path::to_path_buf))
            .is_some_and(|bundle| {
                reopen_when_gone(std::process::id(), &bundle, "/usr/bin/open", REOPEN_PATIENCE)
                    .spawn()
                    .is_ok()
            });
        if waiting {
            app.exit(0);
            return;
        }
    }
    app.request_restart();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_installed_app_is_found_from_the_running_executable() {
        use std::path::Path;
        let bundle = |path: &str| app_bundle(Path::new(path)).map(|p| p.to_string_lossy().into_owned());
        assert_eq!(
            bundle("/Applications/Waft.app/Contents/MacOS/Waft").as_deref(),
            Some("/Applications/Waft.app")
        );
        assert_eq!(
            bundle("/Users/someone/Applications/My Apps/Waft.app/Contents/MacOS/Waft").as_deref(),
            Some("/Users/someone/Applications/My Apps/Waft.app")
        );
        // A development build, or anything else that is not inside an app bundle, is left to
        // Tauri's own restart.
        for path in [
            "/work/target/debug/waftmail",
            "/Applications/Waft.app/Contents/Resources/Waft",
            "/Applications/Waft.app/Other/MacOS/Waft",
            "/Applications/Waft/Contents/MacOS/Waft",
            "/Contents/MacOS/Waft",
            "Waft",
        ] {
            assert_eq!(bundle(path), None, "{path}");
        }
    }

    /// A stand-in for the installed app and for `open`, in a folder of its own: a link to
    /// `sleep` at `…/Waft.test/Contents/MacOS/Waft`, and an opener that writes down how it was
    /// called and starts that link from its `start_at`-th call on.
    ///
    /// The stand-in is deliberately not an app bundle and holds no copied program: macOS
    /// assesses a program started from inside a `.app`, and an unsigned copy there brings up
    /// a "Waft is damaged" warning on the developer's screen.
    #[cfg(target_os = "macos")]
    struct StandIn {
        folder: std::path::PathBuf,
        bundle: std::path::PathBuf,
        start_at: u32,
    }

    #[cfg(target_os = "macos")]
    impl StandIn {
        fn new(name: &str, start_at: u32) -> Self {
            use std::os::unix::fs::PermissionsExt;
            let folder = std::env::temp_dir().join(format!("waft-reopen-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&folder);
            // A space and letters outside ASCII in the path, as in "My Apps" or a folder named
            // in Chinese, must survive the helper.
            let bundle = folder.join("My Apps").join("应用").join("Waft.test");
            let binary = bundle.join("Contents").join("MacOS");
            std::fs::create_dir_all(&binary).unwrap();
            std::os::unix::fs::symlink("/bin/sleep", binary.join("Waft")).unwrap();
            let opener = folder.join("open");
            std::fs::write(
                &opener,
                "#!/bin/sh\necho \"$*\" >> \"$WAFT_STAND_IN/calls\"\nfor last; do :; done\n\
                 if [ \"$(wc -l < \"$WAFT_STAND_IN/calls\")\" -ge \"$WAFT_START_AT\" ]; then\n\
                 \"$last/Contents/MacOS/Waft\" 30 > /dev/null 2>&1 &\necho $! >> \"$WAFT_STAND_IN/started\"\nfi\n",
            )
            .unwrap();
            std::fs::set_permissions(&opener, std::fs::Permissions::from_mode(0o755)).unwrap();
            Self { folder, bundle, start_at }
        }

        /// The helper for `old`, set up as the app sets it up, and without a locale, as an app
        /// opened from the Finder or the Dock runs.
        fn helper(&self, old: &std::process::Child, patience: u32) -> std::process::Child {
            reopen_when_gone(old.id(), &self.bundle, self.folder.join("open").to_str().unwrap(), patience)
                .env_remove("LC_ALL")
                .env_remove("LC_CTYPE")
                .env_remove("LANG")
                .env("WAFT_STAND_IN", &self.folder)
                .env("WAFT_START_AT", self.start_at.to_string())
                .spawn()
                .unwrap()
        }

        /// How the opener was called so far, one call per entry.
        fn calls(&self) -> Vec<String> {
            std::fs::read_to_string(self.folder.join("calls"))
                .map(|calls| calls.lines().map(str::to_string).collect())
                .unwrap_or_default()
        }
    }

    #[cfg(target_os = "macos")]
    impl Drop for StandIn {
        fn drop(&mut self) {
            for pid in std::fs::read_to_string(self.folder.join("started")).unwrap_or_default().lines() {
                let _ = std::process::Command::new("kill").arg(pid).status();
            }
            let _ = std::fs::remove_dir_all(&self.folder);
        }
    }

    #[cfg(target_os = "macos")]
    fn running_copy() -> std::process::Child {
        std::process::Command::new("sleep").arg("30").spawn().unwrap()
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_installed_app_is_opened_only_after_the_running_copy_has_quit() {
        let app = StandIn::new("after-quit", 1);
        let mut old = running_copy();
        let mut helper = app.helper(&old, 600);
        std::thread::sleep(std::time::Duration::from_millis(600));
        assert!(helper.try_wait().unwrap().is_none());
        assert!(app.calls().is_empty(), "the app was opened next to the running copy");
        old.kill().unwrap();
        old.wait().unwrap();
        assert!(helper.wait().unwrap().success());
        // Opened the ordinary way, once: the bundle alone, with its space intact, and no `-n`.
        assert_eq!(app.calls(), [app.bundle.to_str().unwrap()]);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_app_is_opened_again_when_the_first_time_started_nothing() {
        let app = StandIn::new("asked-again", 2);
        let mut old = running_copy();
        let mut helper = app.helper(&old, 600);
        old.kill().unwrap();
        old.wait().unwrap();
        assert!(helper.wait().unwrap().success());
        let bundle = app.bundle.to_str().unwrap();
        assert_eq!(app.calls(), [bundle, bundle]);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn an_app_that_never_comes_up_is_finally_started_as_a_new_copy() {
        let app = StandIn::new("last-resort", 6);
        let mut old = running_copy();
        let mut helper = app.helper(&old, 600);
        old.kill().unwrap();
        old.wait().unwrap();
        assert!(helper.wait().unwrap().success());
        let bundle = app.bundle.to_str().unwrap().to_string();
        let mut expected = vec![bundle.clone(); 5];
        expected.push(format!("-n {bundle}"));
        assert_eq!(app.calls(), expected);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_copy_that_will_not_quit_still_gets_the_installed_app_started() {
        let app = StandIn::new("will-not-quit", 1);
        let mut old = running_copy();
        let mut helper = app.helper(&old, 3);
        assert!(helper.wait().unwrap().success());
        assert!(old.try_wait().unwrap().is_none());
        old.kill().unwrap();
        old.wait().unwrap();
        assert_eq!(app.calls(), [format!("-n {}", app.bundle.to_str().unwrap())]);
    }

    #[test]
    fn restart_waits_for_mail_and_account_activity_and_allows_retry() {
        let gate = UpdateGate(Mutex::new(UpdateState::default()));
        let send = gate.begin().unwrap();
        let account_change = gate.begin().unwrap();
        assert!(!gate.reserve());
        drop(send);
        assert!(!gate.reserve());
        drop(account_change);
        assert!(gate.reserve());
        assert!(gate.begin().is_none());
        assert!(!gate.reserve());
        gate.release();
        assert!(gate.begin().is_some());
    }
}
