//! Inference orchestration.
//!
//! The engine wraps a provider adapter with the behaviours the desktop app
//! needs: cooperative cancellation, hard timeouts, structured diagnostics
//! (redacted), and optional fallback to a second provider when the first
//! fails with a retryable error.

use std::sync::Arc;

use anyhow::Result;
use tokio::sync::{mpsc, oneshot};

use free_llm_providers::request::{ChatEvent, ChatRequest};
use free_llm_providers::{ProviderError, factory::Adapter};
use free_llm_storage::redact::redact;

/// What the caller gets back from [`Engine::chat`].
pub struct ChatStream {
    /// Receive deltas and the terminal Done event.
    pub events: mpsc::UnboundedReceiver<ChatEvent>,
    /// Resolves when the stream finishes; Err carries a structured cause.
    pub completion: oneshot::Receiver<Result<StreamOutcome>>,
    /// Cancel the in-flight request (idempotent).
    pub cancel: Arc<dyn Fn() + Send + Sync>,
}

impl Drop for ChatStream {
    fn drop(&mut self) {
        // Dropping the stream cancels the upstream request, so a client that
        // disconnects never leaves a provider call running.
        (self.cancel)();
    }
}

/// Final result of a streamed chat.
#[derive(Debug, Clone)]
pub struct StreamOutcome {
    pub used_fallback: bool,
    pub fallback_reason: Option<String>,
    pub usage: Option<free_llm_providers::request::Usage>,
    pub elapsed: std::time::Duration,
}

/// Hard cap on any single request (defense against hung providers).
pub const REQUEST_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(300);

pub struct Engine;

impl Engine {
    pub fn new() -> Self {
        Self
    }

    /// Start a streamed chat. The returned stream is independent of the
    /// caller's lifetime; drop `ChatStream` to cancel.
    ///
    /// If `fallback` is provided and the primary fails with a retryable
    /// error, the request is retried once on the fallback provider.
    pub async fn chat(
        &self,
        primary: Adapter,
        primary_name: String,
        fallback: Option<(Adapter, String)>,
        req: ChatRequest,
    ) -> Result<ChatStream> {
        let (tx, rx) = mpsc::unbounded_channel();
        let (result_tx, result_rx) = oneshot::channel();
        let cancelled = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let cancel_flag = cancelled.clone();
        let cancel: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            cancel_flag.store(true, std::sync::atomic::Ordering::SeqCst);
        });


        // Background task drives the adapter; the timeout wraps the whole thing.
        tokio::spawn(async move {
            let outcome = run_with_timeout(primary, primary_name, fallback, req, tx.clone(), &cancelled).await;
            let outcome = match outcome {
                Ok(o) => Ok(o),
                Err(e) => Err(anyhow::Error::from(e)),
            };
            let _ = result_tx.send(outcome);
        });

        Ok(ChatStream {
            events: rx,
            completion: result_rx,
            cancel,
        })
    }
}

async fn run_with_timeout(
    primary: Adapter,
    primary_name: String,
    fallback: Option<(Adapter, String)>,
    req: ChatRequest,
    tx: mpsc::UnboundedSender<ChatEvent>,
    cancelled: &std::sync::atomic::AtomicBool,
) -> std::result::Result<StreamOutcome, ProviderError> {
    use free_llm_providers::ErrorKind;

    // Attempt 1: primary.
    let attempt = run_once(primary, &primary_name, &req, tx.clone(), cancelled, REQUEST_TIMEOUT).await;
    match attempt {
        Ok(outcome) => {
            // Terminal Done is forwarded only on overall success, so a failed
            // primary's Done never cuts a fallback stream short.
            let _ = tx.send(ChatEvent::Done(outcome.usage.clone()));
            Ok(outcome)
        }
        Err(e) => {
            log::info!("primary provider {primary_name} failed: {} ({})", e.headline(), redact(&e.to_string()));
            // Fallback only for retryable failures and only when not cancelled.
            if cancelled.load(std::sync::atomic::Ordering::SeqCst) {
                return Err(ProviderError::Cancelled { provider: primary_name });
            }
            let can_fallback = e.retryable() && e.kind() != ErrorKind::Timeout;
            match (can_fallback, fallback) {
                (true, Some((fb, fb_name))) => {
                    log::info!("falling back to {fb_name}");
                    let mut outcome = run_once(fb, &fb_name, &req, tx.clone(), cancelled, REQUEST_TIMEOUT).await?;
                    outcome.used_fallback = true;
                    outcome.fallback_reason = Some(format!("primary {primary_name}: {}", e.headline()));
                    let _ = tx.send(ChatEvent::Done(outcome.usage.clone()));
                    Ok(outcome)
                }
                _ => Err(e),
            }
        }
    }
}

async fn run_once(
    adapter: Adapter,
    name: &str,
    req: &ChatRequest,
    tx: mpsc::UnboundedSender<ChatEvent>,
    cancelled: &std::sync::atomic::AtomicBool,
    timeout: std::time::Duration,
) -> std::result::Result<StreamOutcome, ProviderError> {
    let start = std::time::Instant::now();
    let (inner_tx, mut inner_rx) = mpsc::unbounded_channel::<ChatEvent>();

    let fut = tokio::time::timeout(timeout, adapter.stream_chat(req, inner_tx));
    tokio::pin!(fut);

    // Forward deltas while the task runs; a Drop guard on tx ends the stream
    // when this loop exits.
    let mut usage = None;
    let mut finished = false;
    loop {
        tokio::select! {
            ev = inner_rx.recv() => {
                match ev {
                    Some(ChatEvent::Delta(d)) => {
                        if tx.send(ChatEvent::Delta(d)).is_err() {
                            // Caller went away; treat as cancellation.
                            return Err(ProviderError::Cancelled { provider: name.to_string() });
                        }
                    }
                    Some(ChatEvent::Done(u)) => {
                        usage = u;
                        finished = true;
                        break;
                    }
                    None => break, // sender dropped without Done
                }
            }
            res = &mut fut => {
                // Adapter finished (possibly with error).
                match res {
                    Ok(Ok(())) => {}
                    Ok(Err(e)) => {
                        // Drain any buffered deltas before reporting the error.
                        while let Ok(ev) = inner_rx.try_recv() {
                            if let ChatEvent::Delta(d) = ev {
                                let _ = tx.send(ChatEvent::Delta(d));
                            }
                        }
                        return Err(as_provider_error(e, name));
                    }
                    Err(_) => {
                        return Err(ProviderError::Timeout { provider: name.to_string(), seconds: timeout.as_secs() });
                    }
                }
                // Adapter done; drain remaining events until sender closes.
                while let Some(ev) = inner_rx.recv().await {
                    if let ChatEvent::Done(u) = ev {
                        usage = u;
                    } else if let ChatEvent::Delta(d) = ev {
                        let _ = tx.send(ChatEvent::Delta(d));
                    }
                }
                finished = true;
                break;
            }
        }
    }

    if cancelled.load(std::sync::atomic::Ordering::SeqCst) || !finished {
        return Err(ProviderError::Cancelled { provider: name.to_string() });
    }
    Ok(StreamOutcome {
        used_fallback: false,
        fallback_reason: None,
        usage,
        elapsed: start.elapsed(),
    })
}

fn as_provider_error(e: anyhow::Error, name: &str) -> ProviderError {
    // Adapters return ProviderError wrapped in anyhow; unwrap when possible.
    if let Some(pe) = e.downcast_ref::<ProviderError>() {
        pe.clone()
    } else {
        ProviderError::Network {
            provider: name.to_string(),
            message: redact(&e.to_string()),
        }
    }
}