//! IPC protocol and end-to-end tests.
//!
//! `protocol_roundtrip` covers wire-format stability (serde of every message
//! kind). `server_client_roundtrip` boots the real server on an isolated
//! Unix socket and drives it with the real client — the same path the CLI
//! and the Pi extension take. No network, no real credentials.

use std::time::Duration;

use free_llm_ipc::protocol::{self, Message};

#[test]
fn protocol_roundtrip() {
    // Request.
    let req = protocol::Request {
        v: protocol::PROTOCOL_VERSION,
        id: "r1".into(),
        method: "catalog.providers".into(),
        params: serde_json::json!({}),
    };
    let line = serde_json::to_string(&Message::Request(req.clone())).unwrap();
    let back: Message = serde_json::from_str(&line).unwrap();
    match back {
        Message::Request(r) => assert_eq!(r.method, "catalog.providers"),
        _ => panic!("request did not round-trip"),
    }

    // Success response.
    let ok = protocol::Response::ok("r1", serde_json::json!({ "providers": [] }));
    let line = serde_json::to_string(&Message::Response(ok)).unwrap();
    match serde_json::from_str::<Message>(&line).unwrap() {
        Message::Response(r) => {
            assert!(r.ok);
            assert!(r.error.is_none());
            assert_eq!(r.v, protocol::PROTOCOL_VERSION);
        }
        _ => panic!("response did not round-trip"),
    }

    // Error response carries a structured code.
    let err = protocol::Response::err("r1", protocol::error_code::UNKNOWN_PROVIDER, "nope");
    match serde_json::from_str::<Message>(&serde_json::to_string(&Message::Response(err)).unwrap()).unwrap()
    {
        Message::Response(r) => {
            assert!(!r.ok);
            let e = r.error.expect("error body");
            assert_eq!(e.code, protocol::error_code::UNKNOWN_PROVIDER);
        }
        _ => panic!("response did not round-trip"),
    }

    // Stream events.
    for ev in [
        protocol::Event::delta("s1", "hello"),
        protocol::Event::done("s1", serde_json::json!({ "used_fallback": false })),
        protocol::Event::error("s1", protocol::error_code::PROVIDER_ERROR, "boom"),
    ] {
        let line = serde_json::to_string(&Message::Event(ev.clone())).unwrap();
        match serde_json::from_str::<Message>(&line).unwrap() {
            Message::Event(e) => {
                assert_eq!(e.stream, "s1");
                assert_eq!(e.v, protocol::PROTOCOL_VERSION);
            }
            _ => panic!("event did not round-trip"),
        }
    }
    assert_eq!(protocol::Event::delta("s", "x").kind, "delta");
    assert_eq!(protocol::Event::done("s", serde_json::Value::Null).kind, "done");
    assert_eq!(protocol::Event::error("s", "c", "m").kind, "error");

    // ChatDone defaults survive a wire round-trip.
    let done = protocol::ChatDone::default();
    let v: protocol::ChatDone =
        serde_json::from_str(&serde_json::to_string(&done).unwrap()).unwrap();
    assert!(!v.used_fallback);
    assert_eq!(v.elapsed_ms, 0);
}

#[tokio::test]
async fn server_client_roundtrip() {
    // Isolate every directory the server/client might touch.
    let tmp = std::env::temp_dir().join(format!("free-llm-ipc-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    std::env::set_var("XDG_CONFIG_HOME", tmp.join("config"));
    std::env::set_var("XDG_DATA_HOME", tmp.join("data"));
    std::env::set_var("XDG_STATE_HOME", tmp.join("state"));
    std::env::set_var("XDG_RUNTIME_DIR", tmp.join("run"));

    let sock = tmp.join("test.sock");
    let sock_for_server = sock.clone();
    let core = std::sync::Arc::new(free_llm_core::Core::new().expect("core constructs"));
    let srv = tokio::spawn(async move {
        free_llm_ipc::server::serve_on(sock_for_server, core).await
    });

    // Wait for the socket to appear.
    for _ in 0..100 {
        if sock.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(sock.exists(), "server did not create socket");

    // --- Hello handshake ---
    let mut client = free_llm_ipc::Client::connect_to(&sock).await.expect("connect");
    let caps = client.hello().await.expect("hello");
    assert_eq!(caps["protocol"], protocol::PROTOCOL_VERSION);
    let caps_list = caps["capabilities"].as_array().expect("capabilities array");
    for cap in [protocol::CAP_SERVER_CHAT, protocol::CAP_SERVER_CATALOG, protocol::CAP_SERVER_KEYS, protocol::CAP_SERVER_SETTINGS] {
        assert!(
            caps_list.iter().any(|c| c.as_str() == Some(cap)),
            "server must advertise capability {cap}"
        );
    }

    // --- Catalog ---
    let providers = client.providers().await.expect("providers");
    assert!(providers.len() >= 80, "expected ~88 providers, got {}", providers.len());
    let models = client.models("aethercomputee").await.expect("models");
    assert!(!models.is_empty());
    let err = client.models("no-such-provider").await.unwrap_err();
    assert!(err.to_string().contains("unknown provider"), "structured error expected: {err}");
    let results = client.search("llama", false).await.expect("search");
    assert!(!results.is_empty());

    // --- Settings round-trip through the wire ---
    let mut settings = client.settings().await.expect("settings.get");
    settings["temperature"] = serde_json::json!(0.5);
    client.set_settings(&settings).await.expect("settings.set");
    let back = client.settings().await.expect("settings.get again");
    assert_eq!(back["temperature"], serde_json::json!(0.5));

    // --- Keys ---
    assert!(!client.has_key("no-such-provider").await.expect("has_key"));

    // --- Raw wire: unknown method and version negotiation ---
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::net::UnixStream;
    let (rd, mut wr) = UnixStream::connect(&sock).await.unwrap().into_split();
    let mut lines = BufReader::new(rd).lines();

    wr.write_all(
        serde_json::to_string(&Message::Request(protocol::Request {
            v: protocol::PROTOCOL_VERSION,
            id: "raw1".into(),
            method: "does.not.exist".into(),
            params: serde_json::json!({}),
        }))
        .unwrap()
        .as_bytes(),
    )
    .await
    .unwrap();
    wr.write_all(b"\n").await.unwrap();
    let line = lines.next_line().await.unwrap().expect("response line");
    match serde_json::from_str::<Message>(&line).unwrap() {
        Message::Response(r) => {
            assert!(!r.ok);
            assert_eq!(r.error.unwrap().code, protocol::error_code::UNKNOWN_METHOD);
        }
        _ => panic!("expected response"),
    }

    wr.write_all(
        serde_json::to_string(&Message::Request(protocol::Request {
            v: protocol::PROTOCOL_VERSION + 99,
            id: "raw2".into(),
            method: "hello".into(),
            params: serde_json::json!({}),
        }))
        .unwrap()
        .as_bytes(),
    )
    .await
    .unwrap();
    wr.write_all(b"\n").await.unwrap();
    let line = lines.next_line().await.unwrap().expect("response line");
    match serde_json::from_str::<Message>(&line).unwrap() {
        Message::Response(r) => {
            assert!(!r.ok);
            let e = r.error.unwrap();
            assert_eq!(e.code, protocol::error_code::INVALID_PARAMS);
            assert!(e.message.contains("protocol"), "version error should mention protocol: {}", e.message);
        }
        _ => panic!("expected response"),
    }

    drop(client);
    srv.abort();
    let _ = std::fs::remove_dir_all(&tmp);
}