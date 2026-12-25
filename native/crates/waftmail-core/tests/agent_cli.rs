//! The desktop's own `Waft agent …` (`agent::cli::run_if_requested`, unchanged) and the native
//! client's `waftmail-native --data-dir DIR agent …`, run as separate processes against the
//! native client's bridge: the desktop's command line reaches it as it is, and both print the
//! same JSON and exit with the same codes.
//!
//! This test is its own `main` (`harness = false`) and runs itself as the command:
//! `WAFT_AGENT_CLI_ROLE=desktop` makes it the desktop's command (socket under
//! the platform data directory, redirected to a scratch directory here),
//! `native` the native client's.

use std::ffi::OsString;

const ROLE: &str = "WAFT_AGENT_CLI_ROLE";
/// The desktop's bundle identifier would be here; a short made-up one keeps the socket path
/// under macOS's 104 bytes.
const IDENTIFIER: &str = "wp";

fn main() {
    match std::env::var(ROLE).as_deref() {
        Ok("desktop") => std::process::exit(waftmail_core::desktop_agent_cli_if_requested(IDENTIFIER).unwrap_or(99)),
        Ok("native") => {
            let args: Vec<OsString> = std::env::args_os().skip(1).collect();
            std::process::exit(waftmail_core::run_agent_cli_if_requested(&args).unwrap_or(99))
        }
        _ => {}
    }
    scenario::run();
    println!("agent_cli: ok");
}

mod scenario {
    use super::{IDENTIFIER, ROLE};
    use serde_json::Value;
    use std::io::Write;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};
    use waftmail_core::{AgentAccess, Core};

    struct Run {
        home: PathBuf,
        data: PathBuf,
    }

    /// What a command printed and its exit code.
    #[derive(Debug, PartialEq)]
    struct Answer {
        stdout: String,
        code: i32,
    }

    impl Answer {
        fn json(&self) -> Value {
            serde_json::from_str(&self.stdout).unwrap_or_else(|e| panic!("not JSON ({e}): {}", self.stdout))
        }
    }

    impl Run {
        fn command(&self, role: &str, args: &[&str], stdin: Option<&str>) -> Answer {
            let mut command = Command::new(std::env::current_exe().unwrap());
            command.env(ROLE, role).env("HOME", &self.home);
            command.env("XDG_DATA_HOME", &self.home).env("APPDATA", &self.home);
            match role {
                "desktop" => command.arg("agent"),
                _ => command.arg("--data-dir").arg(&self.data).arg("agent"),
            };
            command.args(args).stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped());
            let mut child = command.spawn().unwrap();
            if let Some(text) = stdin {
                child.stdin.take().unwrap().write_all(text.as_bytes()).unwrap();
            }
            let output = child.wait_with_output().unwrap();
            Answer { stdout: String::from_utf8(output.stdout).unwrap(), code: output.status.code().unwrap_or(-1) }
        }

        fn desktop(&self, args: &[&str]) -> Answer {
            self.command("desktop", args, None)
        }

        fn native(&self, args: &[&str]) -> Answer {
            self.command("native", args, None)
        }

        /// Both command lines, which must answer alike.
        fn both(&self, args: &[&str]) -> Answer {
            let desktop = self.desktop(args);
            let native = self.native(args);
            assert_eq!(desktop, native, "agent {args:?}");
            println!("agent_cli: {:<45} exit {} {}", args.join(" "), desktop.code, desktop.stdout.len());
            desktop
        }
    }

    pub fn run() {
        let base = std::env::var_os("SSD_DEV_TMP_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
        let home = base.join(format!("w{}", &uuid::Uuid::new_v4().simple().to_string()[..10]));
        let base = if cfg!(target_os = "macos") { home.join("Library/Application Support") } else { home.clone() };
        let data = base.join(IDENTIFIER);
        std::fs::create_dir_all(&data).unwrap();
        // Not resolved (`/var` is `/private/var`): the socket path has to fit in 104 bytes.
        let run = Run { home: home.clone(), data: data.clone() };
        let result = std::panic::catch_unwind(|| scenario(&run));
        let _ = std::fs::remove_dir_all(&home);
        if let Err(panic) = result {
            std::panic::resume_unwind(panic);
        }
    }

    fn scenario(run: &Run) {
        let core = Core::open(&run.data).unwrap();
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let (fixture, mail) = waftmail_core::sample::fixture_paths(&root);
        let seeded = waftmail_core::sample::seed_ui_fixture(&core, &fixture, &mail).unwrap();
        let message = |id: &str| seeded.threads.iter().find(|t| t.fixture_id == id).unwrap().message_ids.last().unwrap().clone();

        // Not running yet: both say so.
        let stopped = run.both(&["accounts"]);
        assert_eq!((stopped.code, stopped.json()["error"]["code"].as_str()), (1, Some("unavailable")));
        // Help, without Waft.
        let help = run.both(&["--help"]);
        assert_eq!(help.code, 0);
        assert!(help.stdout.starts_with("Usage: Waft agent <command>"));
        assert_eq!(run.both(&[]), help);

        let access = AgentAccess { enabled: true, all_accounts: false, account_ids: vec!["acct-work".into()], allow_drafts: true };
        assert!(core.save_agent_status(&access).unwrap().listening);

        let accounts = run.both(&["accounts"]);
        assert_eq!(accounts.code, 0);
        assert_eq!(accounts.json()["data"]["accounts"][0]["email"], "alex@lumen.example");
        assert_eq!(run.both(&["accounts", "--json"]), accounts);
        let page = run.both(&["list", "--limit", "2"]);
        let cursor = page.json()["data"]["nextCursor"].as_str().unwrap().to_owned();
        assert_eq!(page.json()["data"]["messages"].as_array().unwrap().len(), 2);
        run.both(&["list", "--limit", "2", "--before", &cursor]);
        run.both(&["list", "--unread"]);
        let found = run.both(&["search", "Migration", "--limit", "5"]);
        assert!(!found.json()["data"]["messages"].as_array().unwrap().is_empty());
        let original = message("t03");
        let read = run.both(&["read", &original]);
        assert_eq!(read.json()["data"]["message"]["isUnread"], true);
        run.both(&["read", &original, "--offset", "40"]);

        // Refusals, and the exit codes that go with them.
        let other = run.both(&["read", &message("t01")]);
        assert_eq!((other.code, other.json()["error"]["code"].as_str()), (1, Some("not_found")));
        for args in [
            &["list", "--limit", "101"][..],
            &["send", original.as_str()],
            &["read", original.as_str(), "--account", "acct-personal"],
            &["draft", "reply", original.as_str()],
            &["list", "--unread", "--unread"],
        ] {
            let refused = run.both(args);
            assert_eq!((refused.code, refused.json()["error"]["code"].as_str()), (2, Some("invalid_request")), "{args:?}");
        }

        // Drafts: the same reply from either command line is the same draft.
        let reply = ["draft", "reply", original.as_str()];
        let desktop = run.command("desktop", &reply, Some("收到，谢谢。\n"));
        let native = run.command("native", &reply, Some("收到，谢谢。\n"));
        assert_eq!(desktop, native);
        assert_eq!(desktop.code, 0, "{}", desktop.stdout);
        let draft = desktop.json()["data"].clone();
        let id = draft["draftId"].as_str().unwrap().to_owned();
        let shown = run.both(&["draft", "show", &id]);
        assert_eq!(shown.json()["data"]["revision"], draft["revision"]);
        // Each command line's update, one after the other, with the revision it was given.
        let update = |role: &str, revision: &str, body: &str| {
            run.command(role, &["draft", "update", &id, "--revision", revision], Some(body))
        };
        let first = update("desktop", draft["revision"].as_str().unwrap(), "第一版");
        assert_eq!(first.code, 0, "{}", first.stdout);
        let stale = update("native", draft["revision"].as_str().unwrap(), "旧版本");
        assert_eq!(stale.json()["error"]["code"], "draft_conflict");
        let second = update("native", first.json()["data"]["revision"].as_str().unwrap(), "第二版");
        assert_eq!(second.code, 0, "{}", second.stdout);
        // A UTF-8 body larger than the pipe buffer must reach the server intact.
        let large = "收到
".repeat(9000);
        let updated = update("native", second.json()["data"]["revision"].as_str().unwrap(), &large);
        assert_eq!(updated.code, 0, "{}", updated.stdout);
        assert_eq!(core.draft_request(&id).unwrap().unwrap().text_body, large);
        // No main window to open it in this test: the desktop's answer to a window that can't open.
        let open = run.both(&["draft", "open", &id]);
        assert_eq!(open.json()["error"]["code"], "window_error");

        // Revoked: both are turned away.
        let off = AgentAccess { enabled: false, ..access };
        assert!(!core.save_agent_status(&off).unwrap().listening);
        let revoked = run.both(&["accounts"]);
        assert_eq!(revoked.json()["error"]["code"], "unavailable");

        // The native command without a data directory, or with the installed app's: nothing to reach.
        let mut bare = Command::new(std::env::current_exe().unwrap());
        let output = bare.env(ROLE, "native").args(["agent", "accounts"]).stdin(Stdio::null()).output().unwrap();
        assert_eq!(output.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&output.stdout).contains("\"unavailable\""));
        let installed = run.home.join("Library/Application Support/app.waftmail.desktop");
        let output = Command::new(std::env::current_exe().unwrap())
            .env(ROLE, "native")
            .arg("--data-dir")
            .arg(&installed)
            .args(["agent", "accounts"])
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&output.stdout).contains("\"unavailable\""));
        assert!(!installed.exists(), "nothing is created there");
        core.stop_agent_bridge();
    }
}
