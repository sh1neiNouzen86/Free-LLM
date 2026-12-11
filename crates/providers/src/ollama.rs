//! Ollama local adapter (http://localhost:11434 by default).
//!
//! Ollama is a genuinely free, local provider: no account, no key, no quota.
//! Stream format is NDJSON (one JSON object per line), not SSE.

use std::time::Duration;

use anyhow::Result;
use serde_json::json;
use tokio::sync::mpsc;

use crate::error::ProviderError;
use crate::request::{ChatEvent, ChatRequest};

pub struct OllamaAdapter {
    pub provider: String,
    pub base_url: String,
    http: reqwest::Client,
}

impl OllamaAdapter {
    pub fn new(provider: &str, base_url: &str) -> Result<Self> {
        free_llm_catalog::validate_base_url(base_url)
            .map_err(|e| anyhow::anyhow!("invalid base URL for {provider}: {e:#}"))?;
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .read_timeout(Duration::from_secs(300))
            .user_agent(concat!("Free-LLM/", env!("CARGO_PKG_VERSION")))
            .build()?;
        Ok(Self {
            provider: provider.to_string(),
            base_url: base_url.trim_end_matches('/').to_string(),
            http,
        })
    }

    /// Whether a local Ollama server is reachable (used for connection checks).
    pub async fn ping(&self) -> bool {
        matches!(
            self.http.get(format!("{}/api/tags", self.base_url)).send().await,
            Ok(r) if r.status().is_success()
        )
    }

    pub async fn stream_chat(&self, req: &ChatRequest, tx: mpsc::UnboundedSender<ChatEvent>) -> Result<()> {
        let messages: Vec<serde_json::Value> = req
            .messages
            .iter()
            .map(|m| json!({"role": m.role(), "content": m.content()}))
            .collect();
        let mut options = serde_json::Map::new();
        options.insert("temperature".into(), json!(req.temperature.unwrap_or(0.7)));
        if let Some(m) = req.max_tokens {
            options.insert("num_predict".into(), json!(m));
        }
        let body = json!({
            "model": req.model,
            "messages": messages,
            "stream": true,
            "options": options,
        });

        let resp = self
            .http
            .post(format!("{}/api/chat", self.base_url))
            .json(&body)
            .send()
            .await
            .map_err(|e| {
                if e.is_connect() {
                    anyhow::anyhow!("Ollama is not reachable at {}. Start it with `ollama serve`.", self.base_url)
                } else {
                    anyhow::Error::from(crate::error::ProviderError::Network {
                        provider: self.provider.clone(),
                        message: e.to_string(),
                    })
                }
            })?;

        let status = resp.status();
        if !status.is_success() {
            let bytes = resp.bytes().await.unwrap_or_default();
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
        let mut got_any = false;

        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| crate::openai_compat::network_error(&self.provider, e))?;
            buf.extend_from_slice(&chunk);
            while let Some(pos) = buf.iter().position(|b| *b == b'\n') {
                let line_bytes: Vec<u8> = buf.drain(..=pos).collect();
                let line = String::from_utf8_lossy(&line_bytes);
                let line = line.trim();
                if line.is_empty() {
                    continue;
                }
                let value: serde_json::Value = match serde_json::from_str(line) {
                    Ok(v) => v,
                    Err(_) => continue,
                };
                if let Some(err) = value["error"].as_str() {
                    return Err(anyhow::Error::from(ProviderError::Server {
                        provider: self.provider.clone(),
                        message: free_llm_storage::redact::redact(err),
                    }));
                }
                if let Some(text) = value["message"]["content"].as_str() {
                    if !text.is_empty() {
                        got_any = true;
                        let _ = tx.send(ChatEvent::Delta(text.to_string()));
                    }
                }
                if value["done"].as_bool() == Some(true) {
                    let usage = crate::request::Usage {
                        input_tokens: value["prompt_eval_count"].as_u64(),
                        output_tokens: value["eval_count"].as_u64(),
                    };
                    let _ = tx.send(ChatEvent::Done(Some(usage)));
                    return Ok(());
                }
            }
        }
        if !got_any {
            return Err(anyhow::Error::from(ProviderError::InvalidResponse {
                provider: self.provider.clone(),
                message: "stream completed without any content".into(),
            }));
        }
        let _ = tx.send(ChatEvent::Done(None));
        Ok(())
    }

    /// List locally installed models (GET /api/tags).
    pub async fn list_models(&self) -> Result<Vec<String>> {
        let resp = self.http.get(format!("{}/api/tags", self.base_url)).send().await?;
        let value: serde_json::Value = resp.json().await?;
        Ok(value["models"]
            .as_array()
            .map(|arr| arr.iter().filter_map(|m| m["name"].as_str().map(|s| s.to_string())).collect())
            .unwrap_or_default())
    }
}

/// Convenience: build an Ollama adapter for the default local endpoint.
pub fn local_default() -> Result<OllamaAdapter> {
    OllamaAdapter::new("ollama", "http://localhost:11434")
}