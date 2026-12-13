//! Mail translation: the settings page's configuration, the engine test, batch translation with
//! its cache, and clearing the cache.
//!
//! Every method runs the desktop app's command of the same name (`src-tauri/src/commands.rs`,
//! taken by build.rs) with `src-tauri/src/translate.rs` and `ai.rs` compiled whole, so the
//! engines (Google, DeepL, Microsoft, the AI assistant, a custom OpenAI-compatible model), their
//! requests and answers, the prompt, the language codes, the cache (`translation_cache`, keyed by
//! engine, model, target and the segments) and the error texts are the desktop's.
//!
//! Engine keys go through the credential store the process uses (the in-memory store by
//! default, or `app.waftmail.native-dev`; see README.md "Credentials"). Nothing here needs
//! [`Core::start_mail`].

use std::future::Future;

use tauri::Manager;

use crate::api::{Core, Error, Result};
use crate::commands::AppState;
use crate::models::{
    SaveTranslationConfigRequest, TranslateSegmentsRequest, TranslateSegmentsResponse, TranslationConfig,
    TranslationTestResult,
};
use crate::shim::translation_commands as commands;

/// The engine's name as the desktop shows it ("Google 翻译", "DeepL", "微软翻译", "AI 助手",
/// "自定义 AI 翻译"); `providerLabel` in `emailTranslator.ts`.
pub fn provider_display_name(provider: &str) -> &'static str {
    crate::translate::provider_display_name(provider)
}

/// Runs `task` on the shared runtime and returns its result on whatever executor awaits it;
/// the work runs to its end even if the future is dropped, as a desktop command does.
fn on_runtime<T: Send + 'static>(
    task: impl Future<Output = std::result::Result<T, String>> + Send + 'static,
) -> impl Future<Output = Result<T>> + Send + 'static {
    let task = tauri::async_runtime::spawn(task);
    async move { task.await.map_err(|e| Error::from(e.to_string()))?.map_err(Error::from) }
}

impl Core {
    /// `get_translation_config`.
    pub fn translation_config(&self) -> Result<TranslationConfig> {
        Ok(commands::get_translation_config(self.host().state::<AppState>())?)
    }

    /// `save_translation_config`: checks the DeepL and custom addresses, saves or (with an
    /// empty `api_key`) removes the engine's key when one is given, and stores the
    /// configuration with whether the engine is ready (`has_api_key`).
    pub fn save_translation_config(&self, req: SaveTranslationConfigRequest) -> Result<TranslationConfig> {
        Ok(commands::save_translation_config(self.host().state::<AppState>(), req)?)
    }

    /// `test_translation_config`: translates the desktop's sample sentence with the
    /// configuration given (and `api_key` when one is typed), without saving anything.
    pub fn test_translation_config(
        &self,
        req: SaveTranslationConfigRequest,
    ) -> impl Future<Output = Result<TranslationTestResult>> + Send + 'static {
        let app = self.host().clone();
        on_runtime(async move { commands::test_translation_config(app.state::<AppState>(), req).await })
    }

    /// `translate_segments`: one batch of the reader's paragraphs (or a selection, or a
    /// subject) with the saved engine, from the cache when it has this batch.
    pub fn translate_segments(
        &self,
        req: TranslateSegmentsRequest,
    ) -> impl Future<Output = Result<TranslateSegmentsResponse>> + Send + 'static {
        let app = self.host().clone();
        on_runtime(async move { commands::translate_segments(app.state::<AppState>(), req).await })
    }

    /// `clear_translation_cache`: the number of cached translations removed.
    pub fn clear_translation_cache(&self) -> Result<usize> {
        Ok(commands::clear_translation_cache(self.host().state::<AppState>())?)
    }
}

#[cfg(test)]
#[path = "translation_tests.rs"]
mod tests;
