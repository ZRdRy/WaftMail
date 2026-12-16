//! `--demo update-…`: the card's and the dialog's states for screenshots, with the update in
//! ui-reference/update-demos.json (the React reference renders the same one through its
//! updater, scripts/compare-update.sh compares them). Nothing checks or downloads anything.
//!
//! - `update-ready`, `update-downloading`, `update-failed`, `update-installing`: the card;
//! - `update-collapsed`: the icon in a collapsed sidebar; `update-later`: after 稍后;
//! - `update-notes`: the dialog with the history of two versions; `update-notes-plain` with the
//!   plain notes only; `update-notes-link` with none (更新内容见发布页); `update-notes-failed`
//!   after a failed download;
//! - `update-about`, `update-about-checking`: Settings › 关于 with 检查更新, and while it checks.
//!
//! The spinners stand still 0.3 s into their turn, as the reference stops them.

use gpui::{Context, Window};

use super::{Notice, Phase, CURRENT_VERSION};
use crate::app::WaftApp;

const FIXTURE: &str = include_str!("../../../../../ui-reference/update-demos.json");

impl WaftApp {
    pub(in crate::app) fn update_demo(&mut self, demo: &str, window: &mut Window, cx: &mut Context<Self>) {
        if demo == "update-e2e" {
            self.update_e2e(window, cx);
            return;
        }
        let fixture: serde_json::Value = serde_json::from_str(FIXTURE).expect("ui-reference/update-demos.json");
        let notes = fixture["notes"].as_str().map(str::to_owned);
        let history = fixture["history"].clone();
        let (notes, history) = match demo {
            "update-notes-plain" => (notes, serde_json::Value::Null),
            "update-notes-link" => (None, serde_json::Value::Null),
            _ => (notes, history),
        };
        let phase = match demo {
            "update-downloading" => Phase::Downloading,
            "update-failed" | "update-notes-failed" => Phase::DownloadFailed,
            _ => Phase::Ready,
        };
        self.updater.shown_supported = true;
        self.updater.still_spin = true;
        // Settings › 关于 with nothing found yet.
        if demo.starts_with("update-about") {
            self.updater.checking = demo == "update-about-checking";
            self.open_settings(Some("about"), window, cx);
            return;
        }
        self.updater.notice = Some(Notice {
            version: fixture["version"].as_str().unwrap_or_default().to_owned(),
            from: CURRENT_VERSION.to_owned(),
            notes,
            history,
            phase,
        });
        match demo {
            "update-installing" => self.updater.installing = true,
            "update-collapsed" => self.sidebar_collapsed = true,
            "update-later" => self.defer_update(cx),
            demo if demo.starts_with("update-notes") => self.open_update_notes(cx),
            _ => {}
        }
        cx.notify();
    }
}
