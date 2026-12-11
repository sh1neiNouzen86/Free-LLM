//! Anthropic Messages API adapter (api.anthropic.com).
//!
//! Anthropic does not appear as a free provider in the catalog by default,
//! but users may hold keys; this adapter exists so those keys work.

use std::time::Duration;

use anyhow::Result;
use serde_json::json;
use tokio::sync::mpsc;

use crate::error::ProviderError;
use crate::openai_compat::network_error;
use crate::request::{ChatEvent, ChatMessage, ChatRequest, Usage, parse_sse_payload};

pub struct AnthropicAdapter {
    pub provider: String,
    pub base_url: String,
    pub api_key: String,
    http: reqwest::Client,
}

impl AnthropicAdapter {
    pub fn new(provider: &str, base_url: &str, api_key: &str) -> Result<Self> {
        free_llm_catalog::validate_base_url(base_url)
            .map_err(|e| anyhow::anyhow!("invalid base URL for {provider}: {e:#}"))?;
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .read_timeout(Duration::from_secs(300))
            .user_agent(concat!("Free-LLM/", env!("CARGO_PKG_VERSION")))
            .build()?;
        Ok(Self {
            provider: provider.to_string(),
            base_url: base_url.trim_end_matches('/').to_string(),
            api_key: api_key.to_string(),
            http,
        })
    }

    pub async fn stream_chat(&self, req: &ChatRequest, tx: mpsc::UnboundedSender<ChatEvent>) -> Result<()> {
        let system: Vec<&str> = req
            .messages
            .iter()
            .filter_map(|m| match m {
                ChatMessage::System { content } => Some(content.as_str()),
                _ => None,
            })
            .collect();
        let messages: Vec<serde_json::Value> = req
            .messages
            .iter()
            .filter(|m| !matches!(m, ChatMessage::System { .. }))
            .map(|m| {
                json!({
                    "role": if m.role() == "assistant" { "assistant" } else { "user" },
                    "content": m.content(),
                })
            })
            .collect();

        let mut body = json!({
            "model": req.model,
            "max_tokens": req.max_tokens.unwrap_or(4096),
            "messages": messages,
            "stream": true,
        });
        if !system.is_empty() {
            body["system"] = json!(system);
        }
        if let Some(t) = req.temperature {
            body["temperature"] = json!(t);
        }

        let resp = self
            .http
            .post(format!("{}/v1/messages", self.base_url))
            .header("x-api-key", &self.api_key)
            .header("anthropic-version", "2023-06-01")
            .header("accept", "text/event-stream")
            .json(&body)
            .send()
            .await
            .map_err(|e| network_error(&self.provider, e))?;

        let status = resp.status();
        if !status.is_success() {
            let bytes = resp.bytes().await.unwrap_or_default();
            let _ = tx.send(ChatEvent::Done(None));
            return Err(anyhow::Error::from(ProviderError::from_status(
                &self.provider,
                status,
                &String::from_utf8_lossy(&bytes),
                None,
            )));
        }

        use futures::StreamExt;
        let mut stream = resp.bytes_stream();
        let mut buf = Vec::new();
        let mut usage = Usage::default();
        let mut got_any = false;

        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| network_error(&self.provider, e))?;
            buf.extend_from_slice(&chunk);
            while let Some(pos) = buf.iter().position(|b| *b == b'\n') {
                let line_bytes: Vec<u8> = buf.drain(..=pos).collect();
                let line = String::from_utf8_lossy(&line_bytes);
                if let Some(payload) = parse_sse_payload(line.trim_end_matches('\r')) {
                    let value: serde_json::Value = match serde_json::from_str(&payload) {
                        Ok(v) => v,
                        Err(_) => continue,
                    };
                    match value["type"].as_str() {
                        Some("content_block_delta") => {
                            if let Some(text) = value["delta"]["text"].as_str() {
                                if !text.is_empty() {
                                    got_any = true;
                                    let _ = tx.send(ChatEvent::Delta(text.to_string()));
                                }
                            }
                        }
                        Some("message_delta") => {
                            if let Some(u) = value["usage"]["output_tokens"].as_u64() {
                                usage.output_tokens = Some(u);
                            }
                        }
                        Some("message_start") => {
                            if let Some(u) = value["message"]["usage"]["input_tokens"].as_u64() {
                                usage.input_tokens = Some(u);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        if !got_any {
            return Err(anyhow::Error::from(ProviderError::InvalidResponse {
                provider: self.provider.clone(),
                message: "stream completed without any content".into(),
            }));
        }
        let _ = tx.send(ChatEvent::Done(Some(usage)));
        Ok(())
    }
}