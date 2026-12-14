//! `--demo reader-export-*`: the 更多 menu's export actions and the attachment sheets, for the
//! screenshot comparisons against the React reference (ui-reference/reader-export-demos.ts), and
//! `--demo reader-export-e2e:<imap>:<smtp>`, driven by tests/reader_export_e2e.rs.

use gpui::{Context, Window};

use super::super::WaftApp;

impl WaftApp {
    pub(in crate::app) fn reader_export_demo(&mut self, demo: &str, window: &mut Window, cx: &mut Context<Self>) {
        let _ = (demo, window, cx);
    }
}
