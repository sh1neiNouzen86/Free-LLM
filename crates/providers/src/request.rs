//! Chat request/response types shared by all adapters.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "role", rename_all = "snake_case")]
pub enum ChatMessage {
    System { content: String },
    User { content: String },
    Assistant { content: String },
}

impl ChatMessage {
    pub fn role(&self) -> &'static str {
        match self {
            ChatMessage::System { .. } => "system",
            ChatMessage::User { .. } => "user",
            ChatMessage::Assistant { .. } => "assistant",
        }
    }
    pub fn content(&self) -> &str {
        match self {
            ChatMessage::System { content } | ChatMessage::User { content } | ChatMessage::Assistant { content } => content,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ChatRequest {
    pub model: String,
    pub messages: Vec<ChatMessage>,
    pub temperature: Option<f32>,
    pub max_tokens: Option<u32>,
}

/// Streaming events produced by an adapter.
#[derive(Debug, Clone)]
pub enum ChatEvent {
    /// Incremental text delta.
    Delta(String),
    /// Terminal event carrying usage statistics if the provider reported them.
    Done(Option<Usage>),
}

#[derive(Debug, Clone, Default)]
pub struct Usage {
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
}

/// Shared SSE line parsing: `data: {...}` lines, `[DONE]` sentinel.
/// Returns the payload for each data line, skipping comments/heartbeats.
pub fn parse_sse_payload(line: &str) -> Option<String> {
    let line = line.trim();
    if line.is_empty() || line.starts_with(':') {
        return None;
    }
    let data = line.strip_prefix("data:")?.trim();
    if data == "[DONE]" {
        return None;
    }
    Some(data.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sse_parsing() {
        assert_eq!(parse_sse_payload("data: {\"a\":1}"), Some("{\"a\":1}".into()));
        assert_eq!(parse_sse_payload("data: [DONE]"), None);
        assert_eq!(parse_sse_payload(":heartbeat"), None);
        assert_eq!(parse_sse_payload("event: message"), None);
    }
}