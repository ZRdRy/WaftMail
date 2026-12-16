//! The AI assistant (`src-tauri/src/ai.rs`, compiled whole): its settings, the connection test,
//! replies, polishing a draft, questions about selected text, stopping an answer, and the AI
//! review of a mail's security. The native client has no AI interface yet; these are here for
//! it.
//!
//! Every method runs the desktop app's command of the same name (`src-tauri/src/commands.rs`,
//! taken by build.rs). Answers that stream call `on_text` with each piece as the model writes
//! it, on a runtime thread (the desktop sends them to the window through a Tauri channel);
//! [`Core::ai_cancel`] with the same `request_id` stops one.

use std::future::Future;

use tauri::Manager;

use crate::ai::stream::AiStreamEvent;
use crate::api::{Core, Error, Result};
use crate::commands::AppState;
use crate::models::{
    AiConfig, AiPolishRequest, AiPolishResponse, AiReplyRequest, AiReplyResponse, AiTestResult, SaveAiConfigRequest,
    SecurityAnalysis,
};
use crate::shim::ai_commands as commands;

// `ai.rs` makes them public in its `failure` module and re-exports them to the crate.
pub use crate::app::ai::failure::{AiFailure, AiFailureKind};

/// Runs `task` on the shared runtime; a failed task is reported as `failed`.
fn on_runtime<T: Send + 'static, E: Send + 'static>(
    task: impl Future<Output = std::result::Result<T, E>> + Send + 'static,
    failed: impl FnOnce(String) -> E + Send + 'static,
) -> impl Future<Output = std::result::Result<T, E>> + Send + 'static {
    let task = tauri::async_runtime::spawn(task);
    async move { task.await.map_err(|e| failed(e.to_string()))? }
}

fn channel(on_text: impl Fn(&str) + Send + Sync + 'static) -> tauri::ipc::Channel<AiStreamEvent> {
    tauri::ipc::Channel::new(move |event: AiStreamEvent| on_text(&event.delta))
}

impl Core {
    /// `get_ai_config`.
    pub fn ai_config(&self) -> Result<AiConfig> {
        Ok(commands::get_ai_config(self.host().state::<AppState>())?)
    }

    /// `save_ai_config`: checks the address, saves or (with an empty `api_key`) removes the key
    /// when one is given, and stores the settings. Announced as `waftmail://ai-config-changed`.
    pub fn save_ai_config(&self, req: SaveAiConfigRequest) -> Result<AiConfig> {
        let app = self.host().clone();
        Ok(commands::save_ai_config(app.clone(), app.state::<AppState>(), req)?)
    }

    /// `test_ai_connection`: asks the service once with the settings given (and the typed key,
    /// else the saved one).
    pub fn test_ai_connection(&self, req: SaveAiConfigRequest) -> impl Future<Output = Result<AiTestResult>> + Send + 'static {
        on_runtime(async move { Ok(commands::test_ai_connection(req).await) }, Error::from)
    }

    /// `ai_generate_reply`: a reply to the conversation in `req`.
    pub fn ai_generate_reply(
        &self,
        req: AiReplyRequest,
        request_id: String,
        on_text: impl Fn(&str) + Send + Sync + 'static,
    ) -> impl Future<Output = std::result::Result<AiReplyResponse, AiFailure>> + Send + 'static {
        let app = self.host().clone();
        on_runtime(
            async move { commands::ai_generate_reply(app.state::<AppState>(), req, request_id, channel(on_text)).await },
            AiFailure::internal,
        )
    }

    /// `ai_polish_draft`: the draft in `req`, rewritten.
    pub fn ai_polish_draft(
        &self,
        req: AiPolishRequest,
        request_id: String,
        on_text: impl Fn(&str) + Send + Sync + 'static,
    ) -> impl Future<Output = std::result::Result<AiPolishResponse, AiFailure>> + Send + 'static {
        let app = self.host().clone();
        on_runtime(
            async move { commands::ai_polish_draft(app.state::<AppState>(), req, request_id, channel(on_text)).await },
            AiFailure::internal,
        )
    }

    /// `ai_ask_mail_selection`: an answer about selected text, with the mail's body as context
    /// when `context_message_id` names it.
    pub fn ai_ask_mail_selection(
        &self,
        text: String,
        question: String,
        context_message_id: Option<String>,
        request_id: String,
        on_text: impl Fn(&str) + Send + Sync + 'static,
    ) -> impl Future<Output = std::result::Result<String, AiFailure>> + Send + 'static {
        let app = self.host().clone();
        on_runtime(
            async move {
                commands::ai_ask_mail_selection(
                    app.state::<AppState>(),
                    text,
                    question,
                    context_message_id,
                    request_id,
                    channel(on_text),
                )
                .await
            },
            AiFailure::internal,
        )
    }

    /// `ai_cancel`: stops the answer `request_id` is still writing; whether there was one.
    pub fn ai_cancel(request_id: &str) -> bool {
        commands::ai_cancel(request_id.to_owned())
    }

    /// `analyze_email_security`: the local verdict, or with `use_ai` the AI's review of it
    /// (kept with the verdict, and reused while the AI settings and language stay the same).
    pub fn analyze_email_security(
        &self,
        message_id: &str,
        force_refresh: bool,
        use_ai: bool,
        language: Option<String>,
    ) -> impl Future<Output = Result<SecurityAnalysis>> + Send + 'static {
        let app = self.host().clone();
        let message_id = message_id.to_owned();
        on_runtime(
            async move {
                commands::analyze_email_security(app.state::<AppState>(), message_id, force_refresh, Some(use_ai), language)
                    .await
                    .map_err(Error::from)
            },
            Error::from,
        )
    }
}

/// `chat_completion` (`ai.rs`): one whole answer from an OpenAI-compatible service, for work
/// done in the background. Runs on the shared runtime; await it on any executor.
pub fn chat_completion(
    base_url: &str,
    api_key: Option<&str>,
    model: &str,
    system_prompt: &str,
    user_prompt: &str,
    json_mode: bool,
) -> impl Future<Output = std::result::Result<String, String>> + Send + 'static {
    let (base_url, api_key, model) = (base_url.to_owned(), api_key.map(str::to_owned), model.to_owned());
    let (system_prompt, user_prompt) = (system_prompt.to_owned(), user_prompt.to_owned());
    on_runtime(
        async move {
            crate::ai::chat_completion(&base_url, api_key.as_deref(), &model, &system_prompt, &user_prompt, json_mode).await
        },
        |e| e,
    )
}

/// `parse_json_value` (`ai.rs`): a model's JSON answer, with Markdown code fences removed.
pub fn parse_json_value(raw: &str) -> std::result::Result<serde_json::Value, String> {
    crate::ai::parse_json_value(raw)
}
