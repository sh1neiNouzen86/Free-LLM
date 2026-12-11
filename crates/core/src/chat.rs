//! Chat orchestration helpers shared by the GUI and the IPC surface.
//!
//! These are thin wrappers over the engine so both call sites stay identical.

use anyhow::Result;

use free_llm_providers::request::ChatMessage;

use crate::Core;

/// Start a chat and hand back the raw event stream.
pub async fn start_chat(
    core: &Core,
    slug: &str,
    model: &str,
    history: Vec<ChatMessage>,
) -> Result<free_llm_inference::ChatStream> {
    let settings = core.settings();
    core.chat(slug, model, history, settings.temperature, settings.max_tokens)
        .await
}