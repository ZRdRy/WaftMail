//! Keys while an input method composes (#142, Windows): the messages it sends posted to the
//! compose window of the release binary, which goes through GPUI's own message loop. No input
//! method is installed or chosen; what WeType itself does is not checked here.
#![cfg(target_os = "windows")]

use std::process::Command;

#[test]
fn keys_belong_to_the_input_method_while_it_composes() {
    let app = std::env::var_os("WAFT_E2E_APP").unwrap_or_else(|| env!("CARGO_BIN_EXE_waftmail-native").into());
    let run = Command::new(app).args(["--lang", "en", "--theme", "light", "--demo", "compose:ime-keys"]).output().unwrap();
    let said = String::from_utf8_lossy(&run.stdout);
    let lines: Vec<&str> = said.lines().filter_map(|l| l.strip_prefix("[ime-e2e] ")).collect();
    assert_eq!(lines, ["keys reach the body true", "composing keeps them from it true", "then they reach it again true", "done"], "{run:?}");
}
