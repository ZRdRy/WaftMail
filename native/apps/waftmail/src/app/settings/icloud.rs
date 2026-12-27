//! iCloud sync on Settings › 账号, above WebDAV 同步: the switch, how many mailboxes are shared and
//! when, the devices that share them, and what waits for the reader (icloud/card.rs). To someone
//! without a mailbox on this Mac, 添加邮箱账号 offers to bring all of them from iCloud instead
//! (icloud/offer.rs). Both draw what [`ICloudState`] holds.
//!
//! The syncing is the mail core's (`waftmail_core::icloud`), which announces what changed
//! ([`ICLOUD_CHANGED`](waftmail_core::icloud::ICLOUD_CHANGED)). It is asked for a round as well when
//! the card or the offer comes up, and when the window comes back to the front while one shows:
//! signing in to iCloud in System Settings is announced by nothing. So nobody has to ask for one
//! with a button.

mod card;
mod demo;
mod e2e;
mod offer;

use std::cell::Cell;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::time::Duration;

use gpui::{Bounds, Context, Pixels, Task, Window};
use waftmail_core::icloud::{ICloudAccess, ICloudStatus};

use super::WaftApp;

/// The Apple Account pane of System Settings: signing in to iCloud, and iCloud's Passwords.
const APPLE_ACCOUNT: &str = "x-apple.systempreferences:com.apple.systempreferences.AppleIDSettings";

/// What the reader asked for and the core is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Work {
    TurnOn,
    TurnOff,
    Erase,
    Upload,
}

/// What the card asks before it is done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Question {
    TurnOff,
    Erase,
    /// Replacing what is in iCloud, whose key never came, with what this Mac has.
    StartOver,
}

#[derive(Default)]
pub struct ICloudState {
    /// As the core last said.
    pub(crate) status: ICloudStatus,
    working: Option<Work>,
    asking: Option<Question>,
    /// Where the question's buttons are drawn.
    buttons: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// Why the last thing asked for did not work: the core's message, translated where it shows.
    error: Option<String>,
    /// The page with the card is open.
    mounted: bool,
    /// Draws the card again now and then: 刚刚同步 is true for a minute only.
    clock: Option<Task<()>>,
    /// Screenshots: drawn from the values set, without asking the core.
    frozen: bool,
}

impl ICloudState {
    /// Where the switch stands: where the reader has put it, already while the core works.
    pub(crate) fn on(&self) -> bool {
        match self.working {
            Some(Work::TurnOn | Work::Upload) => true,
            Some(Work::TurnOff) => false,
            _ => self.status.on && self.status.access == ICloudAccess::Ready,
        }
    }
}

impl WaftApp {
    // ------------------------------------------------------------------ how it stands

    /// The page with the card opens.
    pub(super) fn mount_icloud(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.settings.icloud.mounted, true) {
            return;
        }
        self.refresh_icloud(window, cx);
        self.settings.icloud.clock = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(10)).await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        }));
    }

    /// The page goes, and with it what the card asked. What the core is doing goes on.
    pub(super) fn unmount_icloud(&mut self) {
        let state = &mut self.settings.icloud;
        state.mounted = false;
        state.clock = None;
        state.asking = None;
        state.error = None;
    }

    /// The window is in front again.
    pub(crate) fn icloud_window_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.icloud.mounted || self.add_account_open() {
            self.refresh_icloud(window, cx);
        }
    }

    /// Reads how sync stands, and asks for a round unless the core is busy with what the reader
    /// asked for, which ends in one.
    pub(crate) fn refresh_icloud(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.read_icloud(window, cx);
        let state = &self.settings.icloud;
        if state.frozen || state.working.is_some() || state.status.access != ICloudAccess::Ready {
            return;
        }
        let Some(round) = self.mailbox.core.as_ref().map(|core| core.sync_icloud()) else { return };
        cx.spawn_in(window, async move |this, cx| {
            // What went wrong is in the status.
            let _ = round.await;
            let _ = this.update_in(cx, |app, window, cx| app.read_icloud(window, cx));
        })
        .detach();
    }

    /// Reads how sync stands: the core said that it changed, or a round is over.
    pub(crate) fn read_icloud(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let waited = self.waits_for_icloud();
        let state = &mut self.settings.icloud;
        let Some(core) = self.mailbox.core.as_ref().filter(|_| !state.frozen) else { return };
        state.status = core.icloud_status();
        if waited && offer::arrived(&state.status) {
            self.show_brought_mailboxes(window, cx);
        }
        cx.notify();
    }

    // ------------------------------------------------------------------ what the reader does

    /// The switch: on at once, off after a question.
    fn icloud_switch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = &self.settings.icloud;
        if state.working.is_some() || state.status.access != ICloudAccess::Ready {
            return;
        }
        if state.on() {
            let asked = state.asking == Some(Question::TurnOff);
            return self.icloud_ask((!asked).then_some(Question::TurnOff), window, cx);
        }
        self.icloud_work(Work::TurnOn, |_, _, _| {}, window, cx);
    }

    /// Asks `question`, or takes the one asked back.
    fn icloud_ask(&mut self, question: Option<Question>, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.icloud.asking = question;
        cx.notify();
        if question.is_some() {
            // Its buttons come into view, in the frame after the one that draws them.
            cx.on_next_frame(window, |_, window, cx| {
                cx.on_next_frame(window, |app, _, cx| {
                    if let Some(place) = app.settings.icloud.buttons.get() {
                        app.scroll_settings_to_show(place, cx);
                    }
                })
            });
        }
    }

    fn icloud_answer(&mut self, question: Question, window: &mut Window, cx: &mut Context<Self>) {
        let work = match question {
            Question::TurnOff => Work::TurnOff,
            Question::Erase => Work::Erase,
            Question::StartOver => Work::Upload,
        };
        self.icloud_work(work, |_, _, _| {}, window, cx);
    }

    /// Has the core do `work`, one thing at a time; `done` once it is.
    fn icloud_work(
        &mut self,
        work: Work,
        done: impl FnOnce(&mut WaftApp, &mut Window, &mut Context<WaftApp>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = &mut self.settings.icloud;
        let Some(core) = self.mailbox.core.as_ref().filter(|_| !state.frozen && state.working.is_none()) else { return };
        let working: Pin<Box<dyn Future<Output = _>>> = match work {
            Work::TurnOn => Box::pin(core.turn_on_icloud()),
            Work::TurnOff => Box::pin(core.turn_off_icloud(false)),
            Work::Erase => Box::pin(core.turn_off_icloud(true)),
            Work::Upload => Box::pin(core.upload_to_icloud()),
        };
        state.working = Some(work);
        state.asking = None;
        state.error = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = working.await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.settings.icloud.error = result.err().map(|e| e.message().to_owned());
                app.read_icloud(window, cx);
                app.settings.icloud.working = None;
                done(app, window, cx);
            });
        })
        .detach();
    }

    fn open_apple_account(&mut self, cx: &mut Context<Self>) {
        cx.open_url(APPLE_ACCOUNT);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_switch_stands_where_the_reader_put_it() {
        let mut state = ICloudState::default();
        state.status = ICloudStatus { access: ICloudAccess::Ready, ..Default::default() };
        assert!(!state.on());
        state.working = Some(Work::TurnOn);
        assert!(state.on());
        state.status.on = true;
        state.working = None;
        assert!(state.on());
        state.working = Some(Work::TurnOff);
        assert!(!state.on());
        state.working = None;
        state.status.access = ICloudAccess::SignedOut;
        assert!(!state.on(), "nothing syncs without iCloud");
    }

    /// Every text of the card and the offer, and what the core says when something fails, is in
    /// the five catalogs, with the same values to fill in.
    #[test]
    fn every_text_is_in_six_languages() {
        let sources = [
            include_str!("icloud/card.rs"),
            include_str!("icloud/offer.rs"),
            include_str!("../../../../../crates/waftmail-core/src/icloud/mod.rs"),
            include_str!("../../../../../crates/waftmail-core/src/icloud/seal.rs"),
        ];
        // Texts for a log or a developer.
        let unseen = ["移除示例邮箱失败: {e}", "iCloud 同步尚未启动（Core::start_mail）"];
        let texts = regex::Regex::new("\"([^\"\\n]*\\p{Han}[^\"\\n]*)\"").unwrap();
        let mut found = std::collections::BTreeSet::from(["无法使用 iCloud 钥匙串（{0}）"]);
        for source in sources {
            let shown = source.split("#[cfg(test)]\nmod tests {").next().unwrap();
            for line in shown.lines().filter(|line| !line.trim_start().starts_with("//")) {
                found.extend(texts.captures_iter(line).map(|text| text.get(1).unwrap().as_str()).filter(|text| !unseen.contains(text)));
            }
        }
        assert!(found.len() > 30, "{found:?}");
        let values = regex::Regex::new(r"\{\d\}").unwrap();
        for (tag, json) in [
            ("zh-Hant", include_str!("../../../../../../src/i18n/messages/zh-Hant.json")),
            ("en", include_str!("../../../../../../src/i18n/messages/en.json")),
            ("ja", include_str!("../../../../../../src/i18n/messages/ja.json")),
            ("fr", include_str!("../../../../../../src/i18n/messages/fr.json")),
            ("es", include_str!("../../../../../../src/i18n/messages/es.json")),
        ] {
            let catalog: std::collections::HashMap<String, String> = serde_json::from_str(json).unwrap();
            for text in &found {
                let translated = catalog.get(*text).unwrap_or_else(|| panic!("{text:?} is not in {tag}"));
                assert_eq!(values.find_iter(translated).count(), values.find_iter(text).count(), "{text:?} in {tag}");
            }
        }
    }
}
