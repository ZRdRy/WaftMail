//! `--demo triage-…`: the decision model in the sample mailbox, for the comparisons with the
//! React window (native/ui-reference/triage-demos.ts sets up the same): the model set up and
//! ready, the sample conversations sorted as `SAMPLE_TRIAGE` says, and then
//!
//! - `triage-chips`: the inbox with 待回复 and 分类 after the built-in filters, the badges on the
//!   rows and the reader's tag;
//! - `triage-reply`: 待回复 chosen; `triage-category`: 账单与订单 chosen in 分类;
//! - `triage-dropdown`: the 分类 chip's drop-down with its counts;
//! - `triage-menu`: a conversation's menu with its 分类 submenu open;
//! - `triage-tag-menu`: the reader tag's menu;
//! - `triage-compact`: the badges in the 紧凑单行 list;
//! - `triage-settings…`: the settings page in one of its states (settings/decision/demo.rs).

use std::time::Duration;

use gpui::{px, Context, Window};
use waftmail_core::decision_model::DecisionConfig;

use crate::app::menu::{Entry, Item};
use crate::app::{settings, Row, WaftApp};

/// What the decision model concluded about each sample conversation: whether it waits for a
/// reply, and its category.
pub const SAMPLE_TRIAGE: [(&str, bool, &str); 16] = [
    ("t01", false, "receipt"),
    ("t02", false, "verification"),
    ("t03", true, "people"),
    ("t04", false, "notification"),
    ("t05", false, "notification"),
    ("t06", false, "receipt"),
    ("t07", false, "receipt"),
    ("t08", false, "receipt"),
    ("t09", false, "notification"),
    ("t10", false, "notification"),
    ("t11", false, "newsletter"),
    ("t12", true, "people"),
    ("t13", false, "promotion"),
    ("t14", false, "receipt"),
    ("t15", false, "receipt"),
    ("t16", true, "people"),
];

/// TypeSafe's decision model, on and with a key: every filter offered.
pub fn ready_config() -> DecisionConfig {
    DecisionConfig {
        enabled: true,
        provider: "jev".into(),
        base_url: "https://api.typesafe.ai/v1/systemone".into(),
        model: "jev-latest".into(),
        protocol: "systemone".into(),
        reply: true,
        categories: true,
        send_check: true,
        phishing: true,
        has_api_key: true,
    }
}

impl WaftApp {
    /// The sample conversations sorted as `SAMPLE_TRIAGE` says.
    pub(crate) fn sort_sample_mail(&mut self) {
        for (id, reply, category) in SAMPLE_TRIAGE {
            self.mailbox.file_triage(&[id.to_owned()], Some(category), Some(reply));
        }
    }

    pub(crate) fn triage_demo(&mut self, demo: &str, window: &mut Window, cx: &mut Context<Self>) {
        if demo.starts_with("triage-e2e:") {
            self.decision_e2e(demo, window, cx);
            return;
        }
        if let Some(state) = demo.strip_prefix("triage-settings") {
            self.decision_demo(state.trim_start_matches('-'), window, cx);
            return;
        }
        self.sort_sample_mail();
        self.set_decision_config(ready_config(), cx);
        match demo {
            "triage-reply" => self.set_triage_filter(Some("reply".into()), cx),
            "triage-category" => self.set_triage_filter(Some("receipt".into()), cx),
            "triage-compact" => self.change_setting(settings::values::Change::ListDensity("list".into()), cx),
            "triage-menu" => {
                // A right click at (420, 200) on the first conversation, then down to 分类 and
                // into its submenu (ArrowRight highlights its first item).
                let first = self.rows.iter().find_map(|r| match r {
                    Row::Thread(i) => Some(self.mailbox.threads[*i].id.clone()),
                    _ => None,
                });
                let entries = self.thread_menu_entries(first.into_iter().collect());
                self.open_context_menu(gpui::point(px(420.), px(200.)), entries, window, cx);
                let lang = self.lang;
                if let Some(menu) = self.menu.as_mut() {
                    let ix = menu.entries.iter().position(|e| matches!(e, Entry::Item(Item { label, submenu: Some(_), .. }) if *label == lang.t("分类")));
                    menu.highlighted = ix;
                    menu.sub = ix.map(|ix| (ix, Some(0)));
                }
            }
            // Once the chip and the tag have been drawn (the drop-downs open below them).
            "triage-dropdown" | "triage-tag-menu" => {
                let tag = demo == "triage-tag-menu";
                cx.spawn_in(window, async move |this, cx| {
                    cx.background_executor().timer(Duration::from_millis(1200)).await;
                    let _ = this.update_in(cx, |app, window, cx| {
                        if tag {
                            if let Some(id) = app.selected.clone() {
                                app.open_tag_menu(id, window, cx);
                            }
                        } else {
                            app.open_category_menu(window, cx);
                        }
                    });
                })
                .detach();
            }
            _ => {}
        }
        self.refresh_threads(None, cx);
        cx.notify();
    }
}
