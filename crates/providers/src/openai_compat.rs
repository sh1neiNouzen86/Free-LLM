//! OpenAI-compatible chat completions adapter.
//!
//! Works with OpenAI, Groq, Cerebras, OpenRouter, Google AI Studio's
//! OpenAI-compatible endpoint, Cloudflare Workers AI, and the many
//! OpenAI-compatible proxies in the catalog.

use std::time::Duration;

use anyhow::Result;
use serde_json::json;
use tokio::sync::mpsc;

use crate::error::ProviderError;
use crate::request::{ChatEvent, ChatRequest, Usage, parse_sse_payload};

/// Maximum accepted non-streaming response body (2 MiB).
const MAX_RESPONSE_BYTES: usize = 2 * 1024 * 1024;

pub struct OpenAiCompatAdapter {
    pub provider: String,
    pub base_url: String,
    pub api_key: Option<String>,
    http: reqwest::Client,
}

impl OpenAiCompatAdapter {
    pub fn new(provider: &str, base_url: &str, api_key: Option<String>) -> Result<Self> {
        // Reuse the catalog's endpoint validation.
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
            api_key,
            http,
        })
    }

    /// Stream a chat completion. Deltas are sent on `tx`; a final `Done`
    /// event terminates the stream.
    pub async fn stream_chat(&self, req: &ChatRequest, tx: mpsc::UnboundedSender<ChatEvent>) -> Result<()> {
        let mut body = json!({
            "model": req.model,
            "messages": req.messages.iter().map(|m| json!({"role": m.role(), "content": m.content()})).collect::<Vec<_>>(),
            "stream": true,
        });
        if let Some(t) = req.temperature {
            body["temperature"] = json!(t);
        }
        if let Some(m) = req.max_tokens {
            body["max_tokens"] = json!(m);
        }

        let mut builder = self
            .http
            .post(format!("{}/chat/completions", self.base_url))
            .header("accept", "text/event-stream")
            .json(&body);
        if let Some(key) = &self.api_key {
            builder = builder.bearer_auth(key);
        }

        let resp = builder.send().await.map_err(|e| network_error(&self.provider, e))?;
        let status = resp.status();
        if !status.is_success() {
            let retry_after = resp
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse().ok());
            let bytes = resp.bytes().await.unwrap_or_default();
            let body = String::from_utf8_lossy(&bytes);
            let _ = tx.send(ChatEvent::Done(None));
            Err(anyhow::Error::from(ProviderError::from_status(
                &self.provider,
                status,
                &body,
                retry_after,
            )))
        } else {
            self.consume_sse(resp, tx).await
        }
    }

    async fn consume_sse(&self, resp: reqwest::Response, tx: mpsc::UnboundedSender<ChatEvent>) -> Result<()> {
        use futures::StreamExt;
        let mut stream = resp.bytes_stream();
        let mut buf = Vec::new();
        let mut usage = None;
        let mut got_any = false;

        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| network_error(&self.provider, e))?;
            if buf.len() + chunk.len() > 8 * MAX_RESPONSE_BYTES {
                let _ = tx.send(ChatEvent::Done(None));
                return Err(anyhow::Error::from(ProviderError::Server {
                    provider: self.provider.clone(),
                    message: "response exceeded 16 MiB streaming cap".into(),
                }));
            }
            buf.extend_from_slice(&chunk);
            // Split on newlines; keep the last (possibly partial) line.
            while let Some(pos) = buf.iter().position(|b| *b == b'\n') {
                let line_bytes: Vec<u8> = buf.drain(..=pos).collect();
                let line = String::from_utf8_lossy(&line_bytes);
                let line = line.trim_end_matches('\r');
                if let Some(payload) = parse_sse_payload(line) {
                    let value: serde_json::Value = serde_json::from_str(&payload).map_err(|e| ProviderError::InvalidResponse {
                        provider: self.provider.clone(),
                        message: format!("malformed chunk: {e}"),
                    })?;
                    if let Some(delta) = value["choices"][0]["delta"]["content"].as_str() {
                        if !delta.is_empty() {
                            got_any = true;
                            let _ = tx.send(ChatEvent::Delta(delta.to_string()));
                        }
                    }
                    if let Some(u) = value.get("usage") {
                        usage = Some(Usage {
                            input_tokens: u["prompt_tokens"].as_u64(),
                            output_tokens: u["completion_tokens"].as_u64(),
                        });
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
        let _ = tx.send(ChatEvent::Done(usage));
        Ok(())
    }

    /// List models available on this endpoint (GET /models).
    pub async fn list_models(&self) -> Result<Vec<String>> {
        let mut builder = self.http.get(format!("{}/models", self.base_url));
        if let Some(key) = &self.api_key {
            builder = builder.bearer_auth(key);
        }
        let resp = builder.send().await.map_err(|e| network_error(&self.provider, e))?;
        let status = resp.status();
        let bytes = resp.bytes().await?;
        if bytes.len() > MAX_RESPONSE_BYTES {
            anyhow::bail!("response too large");
        }
        if !status.is_success() {
            return Err(anyhow::Error::from(ProviderError::from_status(
                &self.provider,
                status,
                &String::from_utf8_lossy(&bytes),
                None,
            )));
        }
        let value: serde_json::Value = serde_json::from_slice(&bytes)?;
        Ok(value["data"]
            .as_array()
            .map(|arr| arr.iter().filter_map(|m| m["id"].as_str().map(|s| s.to_string())).collect())
            .unwrap_or_default())
    }
}

pub(crate) fn network_error(provider: &str, e: reqwest::Error) -> ProviderError {
    if e.is_timeout() {
        ProviderError::Timeout {
            provider: provider.to_string(),
            seconds: 300,
        }
    } else {
        ProviderError::Network {
            provider: provider.to_string(),
            message: free_llm_storage::redact::redact(&e.to_string()),
        }
    }
}