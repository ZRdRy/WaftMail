//! `--demo settings-icloud-…`: Settings › 账号 scrolled to the iCloud card in one of its states, and
//! `--demo add-account-icloud…`: 添加邮箱账号 with what is in iCloud (for a data directory without a
//! mailbox). For screenshots: drawn from the values set here, without asking the core (`frozen`).
//! What the buttons do is covered by `settings-icloud-e2e` (e2e.rs).
//!
//! - `settings-icloud-`: `on`, `off`, `turning-on`, `stop` (停止同步 asked), `erase` (删除 asked),
//!   `erasing`, `signed-out`, `key`, `start-over` (重新开始 asked), `emptied`, `issue`, `long`.
//! - `add-account-icloud`, `-bringing`, `-key`.

use gpui::{Context, Window};
use waftmail_core::icloud::{ICloudAccess, ICloudDevice, ICloudHold, ICloudStatus};

use super::super::WaftApp;
use super::{ICloudState, Question, Work};

const DAY: i64 = 86_400_000;

/// Four devices that share three mailboxes, this Mac among them.
fn shared() -> ICloudStatus {
    let now = chrono::Utc::now().timestamp_millis();
    let device = |name: &str, kind: &str, days: i64, this_device: bool| ICloudDevice {
        name: name.into(),
        kind: kind.into(),
        last_seen: (now / DAY - days) * DAY,
        this_device,
    };
    ICloudStatus {
        access: ICloudAccess::Ready,
        on: true,
        last_synced_at: Some(now - 5_000),
        mailboxes: ["alex.chen@example.test", "alex@lumen.example", "mara@example.test"].map(str::to_owned).into(),
        devices: vec![
            device("iPad", "ipad", 1, false),
            device("Alex Chen’s iPhone", "iphone", 0, false),
            device("MacBook Pro", "mac", 0, true),
            device("Mac mini", "mac", 16, false),
        ],
        ..Default::default()
    }
}

fn state(demo: &str) -> ICloudState {
    let mut state = ICloudState { status: shared(), frozen: true, mounted: true, ..Default::default() };
    let status = &mut state.status;
    match demo {
        "off" | "offer" => status.on = false,
        "turning-on" | "bringing" => {
            status.on = false;
            state.working = Some(Work::TurnOn);
        }
        "stop" => state.asking = Some(Question::TurnOff),
        "erase" => state.asking = Some(Question::Erase),
        "erasing" => state.working = Some(Work::Erase),
        "signed-out" => *status = ICloudStatus { access: ICloudAccess::SignedOut, ..Default::default() },
        "key" | "start-over" => {
            *status = ICloudStatus { access: ICloudAccess::Ready, on: true, hold: Some(ICloudHold::Key), ..Default::default() };
            state.asking = (demo == "start-over").then_some(Question::StartOver);
        }
        "emptied" => {
            *status = ICloudStatus { access: ICloudAccess::Ready, on: true, hold: Some(ICloudHold::Emptied), ..Default::default() };
        }
        "issue" => {
            status.last_synced_at = Some(chrono::Utc::now().timestamp_millis() - 3 * 3_600_000);
            status.issue = Some("无法使用 iCloud 钥匙串（-25291）".into());
        }
        "long" => {
            status.long_templates = vec!["季度回顾".into()];
            status.long_signatures = vec!["alex@lumen.example".into()];
        }
        _ => {}
    }
    state
}

impl WaftApp {
    pub(in crate::app::settings) fn icloud_demo(&mut self, demo: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let "e2e" | "e2e-key" = demo {
            return self.run_icloud_e2e(demo == "e2e-key", window, cx);
        }
        self.settings.icloud = state(demo);
        self.open_settings(Some("accounts"), window, cx);
        // Everything open on the page as it was set, and the end of the page, where the card is.
        self.settings.icloud = state(demo);
        self.scroll_settings_to_bottom(window, cx);
        cx.notify();
    }

    /// `add-account-icloud`, `-bringing` and `-key`.
    pub(crate) fn icloud_offer_demo(&mut self, demo: &str) {
        self.settings.icloud = state(if demo.is_empty() { "offer" } else { demo });
    }
}
