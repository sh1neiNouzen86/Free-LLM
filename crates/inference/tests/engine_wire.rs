//! Wire-level tests for the inference [`Engine`]: streaming, fallback on
//! retryable errors, no fallback on auth errors, and cancellation.
//!
//! All tests run the engine against a local mock HTTP server on loopback;
//! no real provider is contacted.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use free_llm_inference::Engine;
use free_llm_providers::factory::Adapter;
use free_llm_providers::openai_compat::OpenAiCompatAdapter;
use free_llm_providers::request::{ChatEvent, ChatMessage, ChatRequest};
use free_llm_providers::ErrorKind;

/// One scripted response: HTTP status, body, and optional delay (ms) before
/// each write of the body (used to simulate a slow provider).
#[derive(Clone)]
struct Reply {
    status: u16,
    body: String,
    write_delay_ms: u64,
}

impl Reply {
    fn sse(tokens: &[&str], usage: Option<(u64, u64)>) -> Self {
        let mut body = String::new();
        for t in tokens {
            body.push_str(&format!("data: {{\"choices\":[{{\"delta\":{{\"content\":\"{t}\"}}}}]}}\n\n"));
        }
        if let Some((i, o)) = usage {
            body.push_str(&format!(
                "data: {{\"usage\":{{\"prompt_tokens\":{i},\"completion_tokens\":{o}}}}}\n\n"
            ));
        }
        body.push_str("data: [DONE]\n\n");
        Self { status: 200, body, write_delay_ms: 0 }
    }
    fn status(code: u16) -> Self {
        Self { status: code, body: r#"{"error":{"message":"mock failure"}}"#.into(), write_delay_ms: 0 }
    }
}

/// Mock server that serves one scripted reply per connection, in order.
/// Extra connections reuse the last script entry.
fn spawn_mock_server(script: Vec<Reply>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().unwrap().port();
    let script = Arc::new(script);
    let conn_count = Arc::new(AtomicUsize::new(0));
    let script_bg = script.clone();
    let count_bg = conn_count.clone();

    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            // Drain the request (we do not inspect it).
            let mut buf = [0u8; 8192];
            let mut request = Vec::new();
            loop {
                match stream.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        request.extend_from_slice(&buf[..n]);
                        if String::from_utf8_lossy(&request).contains("\r\n\r\n") {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
            let idx = count_bg.fetch_add(1, Ordering::SeqCst);
            let reply = script_bg
                .get(idx.min(script_bg.len() - 1))
                .cloned()
                .unwrap_or_else(|| Reply::status(500));
            let head = format!(
                "HTTP/1.1 {} X\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n",
                reply.status
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.flush();
            for chunk in reply.body.split("\n\n") {
                if reply.write_delay_ms > 0 {
                    std::thread::sleep(Duration::from_millis(reply.write_delay_ms));
                }
                let _ = stream.write_all(chunk.as_bytes());
                let _ = stream.write_all(b"\n\n");
                let _ = stream.flush();
            }
        }
    });

    format!("http://127.0.0.1:{port}")
}

fn openai_adapter(base: &str, name: &str) -> Adapter {
    Adapter::OpenAi(OpenAiCompatAdapter::new(name, base, None).unwrap())
}

fn request() -> ChatRequest {
    ChatRequest {
        model: "test-model".into(),
        messages: vec![ChatMessage::User { content: "hello".into() }],
        temperature: None,
        max_tokens: None,
    }
}

#[tokio::test]
async fn streams_deltas_and_completes_with_usage() {
    let base = spawn_mock_server(vec![Reply::sse(&["one", "two"], Some((10, 5)))]);
    let engine = Engine::new();
    let mut stream = match engine
        .chat(openai_adapter(&base, "primary"), "primary".into(), None, request())
        .await
    {
        Ok(s) => s,
        Err(e) => panic!("chat should start: {e}"),
    };

    let mut deltas = Vec::new();
    let mut done_usage = None;
    while let Some(ev) = stream.events.recv().await {
        match ev {
            ChatEvent::Delta(d) => deltas.push(d),
            ChatEvent::Done(u) => {
                done_usage = u;
                break;
            }
        }
    }
    let outcome = tokio::time::timeout(Duration::from_secs(10), &mut stream.completion)
        .await
        .expect("stream should finish")
        .expect("channel should deliver")
        .expect("stream should succeed");

    assert_eq!(deltas, vec!["one", "two"]);
    assert!(!outcome.used_fallback);
    assert_eq!(outcome.usage.unwrap().input_tokens, Some(10));
    assert_eq!(done_usage.unwrap().output_tokens, Some(5));
}

#[tokio::test]
async fn falls_back_to_secondary_on_retryable_server_error() {
    let base = spawn_mock_server(vec![Reply::status(500), Reply::sse(&["ok"], None)]);
    let engine = Engine::new();
    let primary = openai_adapter(&base, "primary");
    let fallback = openai_adapter(&base, "fallback");
    let mut stream = match engine
        .chat(primary, "primary".into(), Some((fallback, "fallback".into())), request())
        .await
    {
        Ok(s) => s,
        Err(e) => panic!("chat should start: {e}"),
    };

    let mut deltas = Vec::new();
    while let Some(ev) = stream.events.recv().await {
        if let ChatEvent::Done(_) = ev {
            break;
        }
        if let ChatEvent::Delta(d) = ev {
            deltas.push(d);
        }
    }
    let outcome = tokio::time::timeout(Duration::from_secs(10), &mut stream.completion)
        .await
        .expect("stream should finish")
        .expect("channel should deliver")
        .expect("stream should succeed");

    assert_eq!(deltas, vec!["ok"]);
    assert!(outcome.used_fallback, "retryable primary failure must fall back");
    let reason = outcome.fallback_reason.expect("fallback reason");
    assert!(reason.contains("primary"), "reason should name the failed provider: {reason}");
}

#[tokio::test]
async fn does_not_fall_back_on_auth_error() {
    let base = spawn_mock_server(vec![Reply::status(401)]);
    let engine = Engine::new();
    let primary = openai_adapter(&base, "primary");
    let fallback = openai_adapter(&base, "fallback");
    let mut stream = match engine
        .chat(primary, "primary".into(), Some((fallback, "fallback".into())), request())
        .await
    {
        Ok(s) => s,
        Err(e) => panic!("chat should start: {e}"),
    };

    // Drain events; the adapter sends Done(None) before the error surfaces.
    while stream.events.recv().await.is_some() {}
    let err = tokio::time::timeout(Duration::from_secs(10), &mut stream.completion)
        .await
        .expect("stream should finish")
        .expect("channel should deliver")
        .expect_err("auth error must not succeed");
    let provider_err = err
        .downcast_ref::<free_llm_providers::ProviderError>()
        .expect("structured provider error");
    assert_eq!(provider_err.kind(), ErrorKind::Auth);
    assert!(!provider_err.retryable(), "auth errors are not retryable");
}

#[tokio::test]
async fn cancellation_reports_cancelled_outcome() {
    // Slow provider: each chunk is written 300ms after the previous one, so
    // the first delta arrives well before DONE. Cancel in between; the
    // completion must resolve as Cancelled, not Done.
    let base = spawn_mock_server(vec![Reply {
        status: 200,
        body: "data: {\"choices\":[{\"delta\":{\"content\":\"partial\"}}]}\n\n\
             data: [DONE]\n\n"
            .into(),
        write_delay_ms: 300,
    }]);
    let engine = Engine::new();
    let mut stream = match engine
        .chat(openai_adapter(&base, "slow"), "slow".into(), None, request())
        .await
    {
        Ok(s) => s,
        Err(e) => panic!("chat should start: {e}"),
    };

    // Wait for the first delta, then cancel before the server sends DONE.
    let first = tokio::time::timeout(Duration::from_secs(5), stream.events.recv())
        .await
        .expect("first delta within 5s")
        .expect("event channel open");
    assert!(matches!(first, ChatEvent::Delta(_)));
    (stream.cancel)();

    let outcome = tokio::time::timeout(Duration::from_secs(5), &mut stream.completion)
        .await
        .expect("completion resolves after cancel")
        .expect("stream resolves")
        .expect_err("cancelled stream must not succeed");
    let provider_err = outcome
        .downcast_ref::<free_llm_providers::ProviderError>()
        .expect("structured provider error");
    assert_eq!(provider_err.kind(), ErrorKind::Cancelled);
}