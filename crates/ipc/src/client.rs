//! IPC client: connect to a running Free-LLM server and issue typed requests.
//!
//! Used by the CLI and (over the same socket) by integrations such as the Pi
//! extension. Chat requests yield deltas through a callback until the stream
//! finishes.

use anyhow::{Context, Result, bail};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;

use crate::protocol::{self, Message, WireMessage, error_code};

pub struct Client {
    reader: BufReader<tokio::io::ReadHalf<UnixStream>>,
    writer: tokio::io::WriteHalf<UnixStream>,
    next_id: u64,
}

impl Client {
    /// Connect to the default socket path (same rules as the server).
    pub async fn connect() -> Result<Self> {
        Self::connect_to(&free_llm_core::socket::socket_path()?).await
    }

    /// Connect to an explicit socket path.
    pub async fn connect_to(path: &std::path::Path) -> Result<Self> {
        let stream = UnixStream::connect(path)
            .await
            .with_context(|| format!("connecting to Free-LLM at {}", path.display()))?;
        let (reader, writer) = tokio::io::split(stream);
        Ok(Self {
            reader: BufReader::new(reader),
            writer,
            next_id: 1,
        })
    }

    fn id(&mut self) -> String {
        let id = format!("c{}", self.next_id);
        self.next_id += 1;
        id
    }

    /// Handshake; returns the server's advertised capabilities.
    pub async fn hello(&mut self) -> Result<serde_json::Value> {
        let id = self.id();
        let req = Message::Request(protocol::Request {
            v: protocol::PROTOCOL_VERSION,
            id: id.clone(),
            method: "hello".into(),
            params: serde_json::json!({ "client": env!("CARGO_PKG_NAME") }),
        });
        let resp = self.request_line(req).await?;
        Self::unwrap(resp)
    }

    /// List catalog providers (summary fields, no secrets).
    pub async fn providers(&mut self) -> Result<Vec<serde_json::Value>> {
        let id = self.id();
        let req = self.request(protocol::Request {
            v: protocol::PROTOCOL_VERSION,
            id,
            method: "catalog.providers".into(),
            params: serde_json::json!({}),
        });
        let result = self.request_line(req).await?;
        let value = Self::unwrap(result)?;
        Ok(value
            .get("providers")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default())
    }

    /// List models for one provider.
    pub async fn models(&mut self, provider: &str) -> Result<Vec<serde_json::Value>> {
        let id = self.id();
        let req = self.request(protocol::Request {
            v: protocol::PROTOCOL_VERSION,
            id,
            method: "catalog.models".into(),
            params: serde_json::json!({ "provider": provider }),
        });
        let result = self.request_line(req).await?;
        let value = Self::unwrap(result)?;
        Ok(value
            .get("models")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default())
    }

    /// Search catalog models.
    pub async fn search(
        &mut self,
        query: &str,
        free_only: bool,
    ) -> Result<Vec<serde_json::Value>> {
        let id = self.id();
        let req = self.request(protocol::Request {
            v: protocol::PROTOCOL_VERSION,
            id,
            method: "catalog.search".into(),
            params: serde_json::json!({ "query": query, "free_only": free_only }),
        });
        let result = self.request_line(req).await?;
        let value = Self::unwrap(result)?;
        Ok(value
            .get("results")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default())
    }

    /// Read settings.
    pub async fn settings(&mut self) -> Result<serde_json::Value> {
        let id = self.id();
        let req = self.request(protocol::Request {
            v: protocol::PROTOCOL_VERSION,
            id,
            method: "settings.get".into(),
            params: serde_json::json!({}),
        });
        Self::unwrap(self.request_line(req).await?)
    }

    /// Write settings.
    pub async fn set_settings(&mut self, settings: &serde_json::Value) -> Result<()> {
        let id = self.id();
        let req = self.request(protocol::Request {
            v: protocol::PROTOCOL_VERSION,
            id,
            method: "settings.set".into(),
            params: settings.clone(),
        });
        Self::unwrap(self.request_line(req).await?).map(|_| ())
    }

    /// Store an API key for a provider (goes to the OS credential store).
    pub async fn set_key(&mut self, provider: &str, key: &str) -> Result<()> {
        let id = self.id();
        let req = self.request(protocol::Request {
            v: protocol::PROTOCOL_VERSION,
            id,
            method: "keys.set".into(),
            params: serde_json::json!({ "provider": provider, "key": key }),
        });
        Self::unwrap(self.request_line(req).await?).map(|_| ())
    }

    /// Delete a stored API key.
    pub async fn delete_key(&mut self, provider: &str) -> Result<()> {
        let id = self.id();
        let req = self.request(protocol::Request {
            v: protocol::PROTOCOL_VERSION,
            id,
            method: "keys.delete".into(),
            params: serde_json::json!({ "provider": provider }),
        });
        Self::unwrap(self.request_line(req).await?).map(|_| ())
    }

    /// Whether a provider has any usable credential (stored or anonymous).
    pub async fn has_key(&mut self, provider: &str) -> Result<bool> {
        let id = self.id();
        let req = self.request(protocol::Request {
            v: protocol::PROTOCOL_VERSION,
            id,
            method: "keys.has".into(),
            params: serde_json::json!({ "provider": provider }),
        });
        let value = Self::unwrap(self.request_line(req).await?)?;
        Ok(value.get("has_key").and_then(|v| v.as_bool()).unwrap_or(false))
    }

    /// Probe a provider's endpoint.
    pub async fn test_provider(&mut self, provider: &str) -> Result<String> {
        let id = self.id();
        let req = self.request(protocol::Request {
            v: protocol::PROTOCOL_VERSION,
            id,
            method: "provider.test".into(),
            params: serde_json::json!({ "provider": provider }),
        });
        let value = Self::unwrap(self.request_line(req).await?)?;
        Ok(value.get("message").and_then(|v| v.as_str()).unwrap_or("ok").to_string())
    }

    /// Stream a chat. Calls `on_delta` for each text chunk; returns the final
    /// outcome (fallback usage, token counts, elapsed time).
    pub async fn chat(
        &mut self,
        provider: &str,
        model: &str,
        messages: Vec<WireMessage>,
        mut on_delta: impl FnMut(&str),
    ) -> Result<protocol::ChatDone> {
        let stream_id = format!("s{}", self.next_id);
        self.next_id += 1;
        let id = self.id();
        let req = self.request(protocol::Request {
            v: protocol::PROTOCOL_VERSION,
            id: id.clone(),
            method: "chat.start".into(),
            params: serde_json::json!({
                "provider": provider,
                "model": model,
                "messages": messages,
                "stream": stream_id,
            }),
        });
        Self::unwrap(self.request_line(req).await?)?;

        // Read events until this stream reports done or error.
        let mut done = None;
        while done.is_none() {
            let line = self
                .read_line()
                .await
                .context("connection lost while streaming")?;
            let Some(line) = line else {
                bail!("server closed the connection mid-stream");
            };
            let msg: Message = serde_json::from_str(line.trim())
                .context("malformed event from server")?;
            let Message::Event(ev) = msg else {
                continue;
            };
            if ev.stream != stream_id {
                continue;
            }
            match ev.kind.as_str() {
                "delta" => {
                    if let Some(text) = ev.payload.get("text").and_then(|v| v.as_str()) {
                        on_delta(text);
                    }
                }
                "done" => {
                    done = Some(
                        serde_json::from_value::<protocol::ChatDone>(ev.payload.clone())
                            .unwrap_or_default(),
                    );
                }
                "error" => {
                    let code = ev.payload.get("code").and_then(|v| v.as_str()).unwrap_or(error_code::PROVIDER_ERROR);
                    let message = ev.payload.get("message").and_then(|v| v.as_str()).unwrap_or("stream failed");
                    bail!("{code}: {message}");
                }
                other => bail!("unknown event kind '{other}'"),
            }
        }
        Ok(done.unwrap_or_default())
    }

    /// Send a request and wait for its response (skipping any interleaved
    /// events from other streams).
    async fn request_line(&mut self, req: Message) -> Result<protocol::Response> {
        let want_id = match &req {
            Message::Request(r) => r.id.clone(),
            _ => String::new(),
        };
        let mut line = serde_json::to_string(&req)?;
        line.push('\n');
        self.writer.write_all(line.as_bytes()).await?;
        self.writer.flush().await?;

        loop {
            let line = self
                .read_line()
                .await
                .context("connection lost waiting for response")?;
            let Some(line) = line else {
                bail!("server closed the connection");
            };
            let msg: Message = serde_json::from_str(line.trim())
                .context("malformed response from server")?;
            if let Message::Response(resp) = msg {
                if resp.id == want_id {
                    return Ok(resp);
                }
            }
            // Events and other responses are ignored here.
        }
    }

    /// Read one newline-terminated line; `None` at EOF.
    async fn read_line(&mut self) -> Result<Option<String>> {
        let mut buf = String::new();
        let n = self.reader.read_line(&mut buf).await?;
        if n == 0 {
            return Ok(None);
        }
        Ok(Some(buf))
    }

    fn request(&mut self, req: protocol::Request) -> Message {
        Message::Request(req)
    }

    fn unwrap(resp: protocol::Response) -> Result<serde_json::Value> {
        if resp.ok {
            Ok(resp.result.unwrap_or_else(|| serde_json::Value::Null))
        } else {
            let err = resp.error.unwrap_or_else(|| {
                protocol::ErrorBody::new(error_code::INTERNAL, "unspecified error")
            });
            bail!("{}: {}", err.code, err.message)
        }
    }
}
