//! Wire-level tests for the OpenAI-compatible adapter against a local mock
//! HTTP server. These regression-test the empty-bearer fix: a provider with no
//! key (or a blank key) must NOT send an `Authorization` header, otherwise
//! anonymous gateways reject the request.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use free_llm_providers::openai_compat::OpenAiCompatAdapter;
use free_llm_providers::request::{ChatEvent, ChatMessage, ChatRequest};
use tokio::sync::mpsc;

/// Captured request headers from the most recent connection.
#[derive(Default, Clone)]
struct Capture {
    authorization: Option<String>,
    requests: usize,
}

/// Start a mock HTTP/1.1 server on an ephemeral loopback port. Returns the
/// base URL and a handle to the captured headers. The server responds to every
/// request with the given SSE body.
fn spawn_mock_server(sse_body: &'static str) -> (String, Arc<Mutex<Capture>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().unwrap().port();
    let capture = Arc::new(Mutex::new(Capture::default()));
    let cap = capture.clone();

    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = match stream {
                Ok(s) => s,
                Err(_) => continue,
            };
            // Read until end of headers; we only need the request line + headers.
            let mut buf = [0u8; 8192];
            let mut request = Vec::new();
            loop {
                let n = match stream.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => n,
                    Err(_) => break,
                };
                request.extend_from_slice(&buf[..n]);
                if String::from_utf8_lossy(&request).contains("\r\n\r\n") {
                    break;
                }
            }
            let text = String::from_utf8_lossy(&request).into_owned();
            let auth = text
                .lines()
                .find(|l| l.to_ascii_lowercase().starts_with("authorization:"))
                .and_then(|l| l.splitn(2, ':').nth(1).map(|s| s.trim().to_string()));
            {
                let mut c = cap.lock().unwrap();
                c.authorization = auth;
                c.requests += 1;
            }

            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n{sse_body}"
            );
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.flush();
        }
    });

    (format!("http://127.0.0.1:{port}"), capture)
}

fn sse_body(tokens: &[&str]) -> String {
    let mut body = String::new();
    for t in tokens {
        body.push_str(&format!("data: {{\"choices\":[{{\"delta\":{{\"content\":\"{t}\"}}}}]}}\n\n"));
    }
    body.push_str("data: [DONE]\n\n");
    body
}

fn request() -> ChatRequest {
    ChatRequest {
        model: "test-model".into(),
        messages: vec![ChatMessage::User { content: "hello".into() }],
        temperature: None,
        max_tokens: None,
    }
}

/// Build a fresh adapter inside the task (the `http` field is private, so we
/// must go through the public constructor) and collect the streamed events.
async fn run_stream(base_url: &str, api_key: Option<String>) -> (Vec<String>, bool) {
    let (tx, mut rx) = mpsc::unbounded_channel();
    let base = base_url.to_string();
    let handle = tokio::spawn(async move {
        let adapter = OpenAiCompatAdapter::new("test", &base, api_key).unwrap();
        adapter.stream_chat(&request(), tx).await
    });
    let mut deltas = Vec::new();
    let mut done = false;
    while let Some(ev) = rx.recv().await {
        match ev {
            ChatEvent::Delta(d) => deltas.push(d),
            ChatEvent::Done(_) => {
                done = true;
                break;
            }
        }
    }
    let _ = handle.await;
    (deltas, done)
}

#[tokio::test]
async fn no_authorization_header_when_key_is_none() {
    let body = sse_body(&["hi"]);
    let (base, cap) = spawn_mock_server(Box::leak(body.into_boxed_str()));
    let (deltas, done) = run_stream(&base, None).await;
    assert!(done, "stream should complete");
    assert_eq!(deltas, vec!["hi"]);
    assert!(cap.lock().unwrap().authorization.is_none(), "must not send Authorization when key is None");
}

#[tokio::test]
async fn empty_string_key_sends_no_authorization_header() {
    // Regression: an empty bearer token was previously sent and rejected by
    // anonymous gateways (PAID_MODEL_AUTH_REQUIRED on kilo-gateway).
    let body = sse_body(&["ok"]);
    let (base, cap) = spawn_mock_server(Box::leak(body.into_boxed_str()));
    let (_, done) = run_stream(&base, Some(String::new())).await;
    assert!(done);
    assert!(cap.lock().unwrap().authorization.is_none(), "blank key must not produce an Authorization header");
}

#[tokio::test]
async fn whitespace_key_sends_no_authorization_header() {
    let body = sse_body(&["ok"]);
    let (base, cap) = spawn_mock_server(Box::leak(body.into_boxed_str()));
    let (_, done) = run_stream(&base, Some("   ".to_string())).await;
    assert!(done);
    assert!(cap.lock().unwrap().authorization.is_none());
}

#[tokio::test]
async fn real_key_produces_bearer_authorization_header() {
    let body = sse_body(&["ok"]);
    let (base, cap) = spawn_mock_server(Box::leak(body.into_boxed_str()));
    let (_, done) = run_stream(&base, Some("sk-test-1234567890".to_string())).await;
    assert!(done);
    let auth = cap.lock().unwrap().authorization.clone().expect("Authorization header expected");
    assert!(auth.starts_with("Bearer "), "expected bearer auth, got {auth}");
}

#[tokio::test]
async fn multiple_deltas_are_streamed_in_order() {
    let body = sse_body(&["one", "two", "three"]);
    let (base, _cap) = spawn_mock_server(Box::leak(body.into_boxed_str()));
    let (deltas, done) = run_stream(&base, None).await;
    assert!(done);
    assert_eq!(deltas, vec!["one", "two", "three"]);
}