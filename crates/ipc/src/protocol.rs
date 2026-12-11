//! Wire types for the Free-LLM local IPC protocol.
//!
//! Framing: one JSON object per line (NDJSON) over a Unix domain socket.
//! The socket lives in the per-user runtime dir with 0600 permissions, so
//! only the owning user can reach it.
//!
//! Versioning: every message carries `v`. The server rejects messages whose
//! version it does not speak; clients negotiate via `hello`.

use serde::{Deserialize, Serialize};

/// Protocol version this build speaks.
pub const PROTOCOL_VERSION: u32 = 1;

/// Capabilities a client can advertise in `hello`.
pub const CAP_CLIENT_CHAT: &str = "chat";
/// Capabilities the server advertises in `hello`.
pub const CAP_SERVER_CHAT: &str = "chat";
pub const CAP_SERVER_CATALOG: &str = "catalog";
pub const CAP_SERVER_KEYS: &str = "keys";
pub const CAP_SERVER_SETTINGS: &str = "settings";

/// Structured error codes returned in `error.code`.
pub mod error_code {
    pub const INVALID_PARAMS: &str = "invalid_params";
    pub const UNKNOWN_METHOD: &str = "unknown_method";
    pub const UNKNOWN_PROVIDER: &str = "unknown_provider";
    pub const PROVIDER_ERROR: &str = "provider_error";
    pub const NOT_FOUND: &str = "not_found";
    pub const INTERNAL: &str = "internal";
}

/// One line on the wire: request, response, or stream event.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Message {
    Request(Request),
    Response(Response),
    Event(Event),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Request {
    pub v: u32,
    pub id: String,
    pub method: String,
    #[serde(default)]
    pub params: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Response {
    pub v: u32,
    pub id: String,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<ErrorBody>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ErrorBody {
    pub code: String,
    pub message: String,
}

impl ErrorBody {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self { code: code.to_string(), message: message.into() }
    }
}

impl Response {
    pub fn ok(id: &str, result: serde_json::Value) -> Self {
        Self { v: PROTOCOL_VERSION, id: id.to_string(), ok: true, result: Some(result), error: None }
    }
    pub fn err(id: &str, code: &str, message: impl Into<String>) -> Self {
        Self {
            v: PROTOCOL_VERSION,
            id: id.to_string(),
            ok: false,
            result: None,
            error: Some(ErrorBody::new(code, message)),
        }
    }
}

/// Streamed chat events, pushed after `chat.start` returns.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Event {
    pub v: u32,
    /// The `stream` id from the originating `chat.start` request.
    pub stream: String,
    /// "delta" | "done" | "error"
    pub kind: String,
    pub payload: serde_json::Value,
}

impl Event {
    pub fn delta(stream: &str, text: &str) -> Self {
        Self {
            v: PROTOCOL_VERSION,
            stream: stream.to_string(),
            kind: "delta".into(),
            payload: serde_json::json!({ "text": text }),
        }
    }
    pub fn done(stream: &str, payload: serde_json::Value) -> Self {
        Self {
            v: PROTOCOL_VERSION,
            stream: stream.to_string(),
            kind: "done".into(),
            payload,
        }
    }
    pub fn error(stream: &str, code: &str, message: impl Into<String>) -> Self {
        Self {
            v: PROTOCOL_VERSION,
            stream: stream.to_string(),
            kind: "error".into(),
            payload: serde_json::json!({ "code": code, "message": message.into() }),
        }
    }
}

/// One chat turn on the wire.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WireMessage {
    /// "system" | "user" | "assistant"
    pub role: String,
    pub content: String,
}

/// Result payload of a finished chat stream.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ChatDone {
    #[serde(default)]
    pub used_fallback: bool,
    #[serde(default)]
    pub fallback_reason: Option<String>,
    #[serde(default)]
    pub input_tokens: Option<u64>,
    #[serde(default)]
    pub output_tokens: Option<u64>,
    #[serde(default)]
    pub elapsed_ms: u64,
}