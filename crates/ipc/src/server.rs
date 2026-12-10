//! IPC server: listens on the local Unix socket and drives [`Core`].
//!
//! One connection = one task. Requests are answered in order; chat requests
//! push [`Event`] lines on the same connection until the stream finishes.

use std::sync::Arc;

use anyhow::{Context, Result};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};

use free_llm_core::Core;
use free_llm_core::socket;

use crate::protocol::{self, Message, WireMessage, ChatDone, error_code};

/// Bind the default socket path and serve forever.
pub async fn serve(core: Arc<Core>) -> Result<()> {
    serve_on(socket::socket_path()?, core).await
}

/// Bind an explicit socket path, removing any stale file first, and serve
/// forever. Used by [`serve`] and by tests that need an isolated socket.
pub async fn serve_on(path: std::path::PathBuf, core: Arc<Core>) -> Result<()> {
    socket::ensure_parent_dir(&path)?;
    socket::remove_if_stale(&path).await;

    let listener = UnixListener::bind(&path)
        .with_context(|| format!("binding IPC socket at {}", path.display()))?;
    socket::restrict_permissions(&path);
    log::info!("IPC server listening on {}", path.display());

    loop {
        let (stream, _) = listener.accept().await?;
        let core = core.clone();
        tokio::spawn(async move {
            if let Err(e) = handle_connection(stream, core).await {
                log::warn!("IPC connection error: {e:#}");
            }
        });
    }
}

async fn handle_connection(stream: UnixStream, core: Arc<Core>) -> Result<()> {
    let (reader, mut writer) = tokio::io::split(stream);
    let mut lines = BufReader::new(reader).lines();

    while let Some(line) = lines.next_line().await? {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let msg: Message = match serde_json::from_str(line) {
            Ok(m) => m,
            Err(e) => {
                let resp = Message::Response(protocol::Response::err(
                    "",
                    error_code::INVALID_PARAMS,
                    format!("malformed message: {e}"),
                ));
                write_line(&mut writer, &resp).await?;
                continue;
            }
        };

        match msg {
            Message::Request(req) => {
                if req.v != protocol::PROTOCOL_VERSION {
                    let resp = Message::Response(protocol::Response::err(
                        &req.id,
                        error_code::INVALID_PARAMS,
                        format!(
                            "protocol v{} not supported (server speaks v{})",
                            req.v,
                            protocol::PROTOCOL_VERSION
                        ),
                    ));
                    write_line(&mut writer, &resp).await?;
                    continue;
                }
                let resp = dispatch(&core, &req.id, &req.method, &req.params).await;
                write_line(&mut writer, &Message::Response(resp)).await?;

                // Chat requests stream events after the initial response.
                if req.method == "chat.start" {
                    let stream_id = req.params.get("stream")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    if !stream_id.is_empty() {
                        stream_chat(&core, &stream_id, &req.params, &mut writer).await?;
                    }
                }
            }
            // Clients must not push events; ignore anything else.
            Message::Response(_) | Message::Event(_) => {}
        }
    }
    Ok(())
}

/// Run a chat to completion, pushing delta/done/error events.
async fn stream_chat(
    core: &Arc<Core>,
    stream_id: &str,
    params: &serde_json::Value,
    writer: &mut tokio::io::WriteHalf<UnixStream>,
) -> Result<()> {
    let provider = params.get("provider").and_then(|v| v.as_str()).unwrap_or("");
    let model = params.get("model").and_then(|v| v.as_str()).unwrap_or("");
    let history = parse_history(params.get("messages"));

    let mut stream = match free_llm_core::start_chat(core, provider, model, history).await {
        Ok(s) => s,
        Err(e) => {
            let ev = Message::Event(protocol::Event::error(
                stream_id,
                error_code::PROVIDER_ERROR,
                free_llm_storage::redact::redact(&format!("{e:#}")),
            ));
            return write_line(writer, &ev).await;
        }
    };

    // Dropping `stream` below cancels the upstream request, which covers
    // client disconnects (write errors propagate out via `?`).
    let mut usage = None;
    while let Some(ev) = stream.events.recv().await {
        match ev {
            free_llm_providers::request::ChatEvent::Delta(text) => {
                let ev = Message::Event(protocol::Event::delta(stream_id, &text));
                write_line(writer, &ev).await?;
            }
            free_llm_providers::request::ChatEvent::Done(u) => {
                usage = u;
            }
        }
    }

    match (&mut stream.completion).await {
        Ok(Ok(outcome)) => {
            let done = ChatDone {
                used_fallback: outcome.used_fallback,
                fallback_reason: outcome.fallback_reason,
                input_tokens: usage.as_ref().and_then(|u| u.input_tokens),
                output_tokens: usage.as_ref().and_then(|u| u.output_tokens),
                elapsed_ms: outcome.elapsed.as_millis() as u64,
            };
            let ev = Message::Event(protocol::Event::done(stream_id, serde_json::to_value(&done).unwrap_or_default()));
            write_line(writer, &ev).await
        }
        Ok(Err(e)) => {
            let ev = Message::Event(protocol::Event::error(
                stream_id,
                error_code::PROVIDER_ERROR,
                free_llm_storage::redact::redact(&format!("{e:#}")),
            ));
            write_line(writer, &ev).await
        }
        Err(_) => {
            let ev = Message::Event(protocol::Event::error(
                stream_id,
                error_code::INTERNAL,
                "stream ended without a result",
            ));
            write_line(writer, &ev).await
        }
    }
}

fn parse_history(v: Option<&serde_json::Value>) -> Vec<free_llm_providers::request::ChatMessage> {
    let mut out = Vec::new();
    if let Some(arr) = v.and_then(|v| v.as_array()) {
        for item in arr {
            if let Ok(wm) = serde_json::from_value::<WireMessage>(item.clone()) {
                use free_llm_providers::request::ChatMessage;
                let m = match wm.role.as_str() {
                    "system" => ChatMessage::System { content: wm.content },
                    "assistant" => ChatMessage::Assistant { content: wm.content },
                    _ => ChatMessage::User { content: wm.content },
                };
                out.push(m);
            }
        }
    }
    out
}

/// Handle one non-streaming request and return its response.
async fn dispatch(
    core: &Arc<Core>,
    id: &str,
    method: &str,
    params: &serde_json::Value,
) -> protocol::Response {
    match method {
        "hello" => {
            let result = serde_json::json!({
                "protocol": protocol::PROTOCOL_VERSION,
                "capabilities": [protocol::CAP_SERVER_CHAT, protocol::CAP_SERVER_CATALOG, protocol::CAP_SERVER_KEYS, protocol::CAP_SERVER_SETTINGS],
                "os_store": core.using_os_store(),
            });
            protocol::Response::ok(id, result)
        }
        "catalog.providers" => {
            let providers: Vec<_> = core.providers().iter().map(provider_summary).collect();
            protocol::Response::ok(id, serde_json::json!({ "providers": providers }))
        }
        "catalog.models" => {
            let slug = params.get("provider").and_then(|v| v.as_str()).unwrap_or("");
            match core.provider(slug) {
                Some(p) => {
                    let models: Vec<_> = p.models.iter().map(model_summary).collect();
                    protocol::Response::ok(id, serde_json::json!({ "models": models }))
                }
                None => protocol::Response::err(id, error_code::UNKNOWN_PROVIDER, format!("unknown provider '{slug}'")),
            }
        }
        "catalog.search" => {
            let q = params.get("query").and_then(|v| v.as_str()).unwrap_or("");
            let free_only = params.get("free_only").and_then(|v| v.as_bool()).unwrap_or(false);
            let filter = if free_only {
                free_llm_catalog::SearchFilter::TrulyFreeOnly
            } else {
                free_llm_catalog::SearchFilter::All
            };
            let entries: Vec<_> = core.catalog_search(q, filter).iter().map(entry_summary).collect();
            protocol::Response::ok(id, serde_json::json!({ "results": entries }))
        }
        "settings.get" => match serde_json::to_value(core.settings()) {
            Ok(v) => protocol::Response::ok(id, v),
            Err(e) => protocol::Response::err(id, error_code::INTERNAL, format!("{e:#}")),
        },
        "settings.set" => {
            match serde_json::from_value::<free_llm_storage::Settings>(params.clone()) {
                Ok(s) => match core.save_settings(&s) {
                    Ok(()) => protocol::Response::ok(id, serde_json::json!({ "saved": true })),
                    Err(e) => protocol::Response::err(id, error_code::INTERNAL, format!("{e:#}")),
                },
                Err(e) => protocol::Response::err(id, error_code::INVALID_PARAMS, format!("{e:#}")),
            }
        }
        "keys.set" => {
            let slug = params.get("provider").and_then(|v| v.as_str()).unwrap_or("");
            let key = params.get("key").and_then(|v| v.as_str()).unwrap_or("");
            if slug.is_empty() || key.is_empty() {
                return protocol::Response::err(id, error_code::INVALID_PARAMS, "provider and key are required");
            }
            match core.set_key(slug, key) {
                Ok(()) => protocol::Response::ok(id, serde_json::json!({ "stored": true, "os_store": core.using_os_store() })),
                Err(e) => protocol::Response::err(id, error_code::INTERNAL, free_llm_storage::redact::redact(&format!("{e:#}"))),
            }
        }
        "keys.delete" => {
            let slug = params.get("provider").and_then(|v| v.as_str()).unwrap_or("");
            match core.delete_key(slug) {
                Ok(()) => protocol::Response::ok(id, serde_json::json!({ "deleted": true })),
                Err(e) => protocol::Response::err(id, error_code::INTERNAL, free_llm_storage::redact::redact(&format!("{e:#}"))),
            }
        }
        "keys.has" => {
            let slug = params.get("provider").and_then(|v| v.as_str()).unwrap_or("");
            protocol::Response::ok(id, serde_json::json!({ "has_key": core.has_key(slug) }))
        }
        "provider.test" => {
            let slug = params.get("provider").and_then(|v| v.as_str()).unwrap_or("");
            match tokio::time::timeout(std::time::Duration::from_secs(25), core.test_connection(slug)).await {
                Ok(Ok(msg)) => protocol::Response::ok(id, serde_json::json!({ "ok": true, "message": msg })),
                Ok(Err(e)) => protocol::Response::err(id, error_code::PROVIDER_ERROR, free_llm_storage::redact::redact(&format!("{e:#}"))),
                Err(_) => protocol::Response::err(id, error_code::PROVIDER_ERROR, "timed out after 25s"),
            }
        }
        "chat.start" => {
            // The actual streaming happens in handle_connection after this ack.
            let provider = params.get("provider").and_then(|v| v.as_str()).unwrap_or("");
            let model = params.get("model").and_then(|v| v.as_str()).unwrap_or("");
            if provider.is_empty() || model.is_empty() {
                return protocol::Response::err(id, error_code::INVALID_PARAMS, "provider and model are required");
            }
            if core.provider(provider).is_none() {
                return protocol::Response::err(id, error_code::UNKNOWN_PROVIDER, format!("unknown provider '{provider}'"));
            }
            protocol::Response::ok(id, serde_json::json!({ "streaming": true }))
        }
        _ => protocol::Response::err(id, error_code::UNKNOWN_METHOD, format!("unknown method '{method}'")),
    }
}

fn provider_summary(p: &free_llm_catalog::Provider) -> serde_json::Value {
    serde_json::json!({
        "slug": p.slug,
        "name": p.name,
        "kind": format!("{:?}", p.kind).to_lowercase(),
        "free_tier": p.free_tier().label(),
        "free_tier_usable": p.free_tier().is_usable_free(),
        "verified": p.verified,
        "signup": format!("{:?}", p.signup()).to_lowercase(),
        "category": p.category,
        "rate_limit": p.rate_limit,
        "daily_limit": p.daily_limit,
        "credits": p.credits,
        "credits_duration": p.credits_duration,
        "openai_compatible": p.openai_compatible,
        // A provider "needs a key" when the user must supply credentials/config:
        // it can't be used anonymously, or it declares required `needs` (e.g.
        // account_id). Deriving this from anonymous_key.is_none() alone
        // mislabelled the ~87 anonymous providers as key-required.
        "needs_key": !p.needs.is_empty() || !p.anonymous_usable(),
        "key_help_url": p.key_help_url,
        "url": p.url,
        "website": p.website,
        "model_count": p.models.len(),
    })
}

fn model_summary(m: &free_llm_catalog::ProviderModel) -> serde_json::Value {
    serde_json::json!({
        "id": m.effective_id(),
        "name": m.name,
        "context": m.context,
        "context_tokens": m.context_tokens,
        "kind": m.kind,
        "vision": m.vision,
    })
}

fn entry_summary(e: &free_llm_catalog::ModelEntry) -> serde_json::Value {
    serde_json::json!({
        "provider_slug": e.provider_slug,
        "provider_name": e.provider_name,
        "free_tier": e.free_tier.label(),
        "free_tier_usable": e.free_tier.is_usable_free(),
        "verified": e.verified,
        "signup": format!("{:?}", e.signup).to_lowercase(),
        "model": model_summary(&e.model),
    })
}

async fn write_line(
    writer: &mut tokio::io::WriteHalf<UnixStream>,
    msg: &Message,
) -> Result<()> {
    let mut line = serde_json::to_string(msg)?;
    line.push('\n');
    writer.write_all(line.as_bytes()).await?;
    writer.flush().await?;
    Ok(())
}