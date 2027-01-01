//! `--demo triage-settings…` and `--demo todo-settings…`: 决策模型 and 待办提取 in the sample
//! mailbox, in the states native/ui-reference/triage-demos.ts puts the React pages in:
//!
//! - `triage-settings`: nothing saved yet (off, Jev, no key);
//! - `-ready`: on with a key, the last pass sorted 12 messages at 09:28;
//! - `-key`: on without a key (还差 API 密钥);
//! - `-working`: a pass running;
//! - `-failure`: the last pass stopped (the key refused), with 重试;
//! - `-backfill`: 补分拣 running;
//! - `-custom`: 自定义 with a model on this computer;
//! - `-refused`: a key typed and 测试连接 refused it (仍然保存);
//! - `todo-settings`: AI set up, 自动提取 on over 48 hours, two example rules added;
//! - `todo-settings-noai`: AI not set up (the banner).

use std::time::Duration;

use chrono::TimeZone;
use gpui::{Context, Window};
use waftmail_core::decision_model::{DecisionConfig, DecisionStatus};
use waftmail_core::models::{AiConfig, AiTestResult};

use super::TODO_EXAMPLES;
use crate::app::settings::ai::AiPane;
use crate::app::settings::values::Change;
use crate::app::triage::demo::ready_config;
use crate::app::WaftApp;

/// 2026-12-10 09:28 here: when the `-ready` demo's last pass went through.
fn checked_at() -> i64 {
    chrono::Local.with_ymd_and_hms(2026, 12, 10, 9, 28, 0).single().map(|t| t.timestamp_millis()).unwrap_or_default()
}

impl WaftApp {
    pub(crate) fn decision_demo(&mut self, state: &str, window: &mut Window, cx: &mut Context<Self>) {
        let mut config = ready_config();
        let mut status = DecisionStatus::default();
        match state {
            "" => config = DecisionConfig::default(),
            "ready" => {
                status.checked_at = Some(checked_at());
                status.decided = 12;
            }
            "key" | "refused" => config.has_api_key = false,
            "working" => status.working = true,
            "failure" => {
                status.error = Some("决策模型拒绝了 API 密钥，请更新密钥".into());
                status.detail = Some("决策模型请求失败 错误 (401): Incorrect API key provided".into());
                status.failed_at = Some(checked_at());
            }
            "backfill" => self.triage.backfilling = true,
            "custom" => {
                config.provider = "custom".into();
                config.base_url = "http://localhost:11434/v1".into();
                config.model = "qwen3:4b".into();
                config.protocol = "chat".into();
                config.has_api_key = false;
            }
            _ => {}
        }
        self.set_decision_config(config, cx);
        self.triage.status = Some(status);
        self.open_settings(Some("ai"), window, cx);
        let refused = state == "refused";
        cx.spawn_in(window, async move |this, cx| {
            // Once the page has been made (as the dialog draws), 决策模型 is chosen.
            cx.background_executor().timer(Duration::from_millis(300)).await;
            let _ = this.update_in(cx, |app, _, cx| {
                app.set_ai_pane(AiPane::Decision, cx);
                if refused {
                    if let Some(page) = app.settings.decision.page.as_mut() {
                        let key = page.key.clone();
                        page.test_result = Some(AiTestResult {
                            ok: false,
                            message: "决策模型请求失败 错误 (401): Incorrect API key provided".into(),
                            detail: String::new(),
                            latency_ms: 0,
                        });
                        key.update(cx, |f, cx| f.set_text("sk-demo-refused-key", cx));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn todo_settings_demo(&mut self, demo: &str, window: &mut Window, cx: &mut Context<Self>) {
        let ready = demo == "todo-settings";
        self.settings.ai.config = Some(AiConfig {
            enabled: ready,
            provider_preset: "deepseek".into(),
            base_url: "https://api.deepseek.com/v1".into(),
            model: "deepseek-flash".into(),
            auto_analyze_phishing: false,
            has_api_key: ready,
            ..Default::default()
        });
        if ready {
            self.change_setting(Change::AutoExtractTodos(true), cx);
            self.change_setting(Change::TodoScanHours(48), cx);
        }
        self.open_settings(Some("aiTodos"), window, cx);
        if ready {
            cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(300)).await;
                let _ = this.update(cx, |app, cx| {
                    // Two of the examples, clicked.
                    app.toggle_todo_example(TODO_EXAMPLES[0], cx);
                    app.toggle_todo_example(TODO_EXAMPLES[1], cx);
                });
            })
            .detach();
        }
    }
}
