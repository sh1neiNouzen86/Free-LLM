//! Structured provider error tests: HTTP status mapping, retryability,
//! user-facing headlines, and secret redaction of provider response bodies.

use free_llm_providers::error::ErrorKind;
use free_llm_providers::ProviderError;
use reqwest::StatusCode;

fn status(code: u16) -> StatusCode {
    StatusCode::from_u16(code).unwrap()
}

#[test]
fn from_status_maps_http_codes() {
    let cases = [
        (401u16, ErrorKind::Auth),
        (403, ErrorKind::Auth),
        (402, ErrorKind::QuotaExceeded),
        (404, ErrorKind::ModelNotFound),
        (429, ErrorKind::RateLimit),
        (400, ErrorKind::Server),
        (418, ErrorKind::Server),
        (500, ErrorKind::Server),
        (503, ErrorKind::Server),
    ];
    for (code, kind) in cases {
        let err = ProviderError::from_status("prov", status(code), "body", None);
        assert_eq!(err.kind(), kind, "status {code} mapped to wrong kind");
    }

    // RateLimit carries the retry-after hint when present.
    let rl = ProviderError::from_status("prov", status(429), "slow down", Some(30));
    match rl {
        ProviderError::RateLimit { retry_after, .. } => assert_eq!(retry_after, Some(30)),
        _ => panic!("429 must be RateLimit"),
    }
}

#[test]
fn retryable_matrix() {
    let mk = |kind: ErrorKind| match kind {
        ErrorKind::Auth => ProviderError::Auth { provider: "p".into(), message: "".into(), hint: "".into() },
        ErrorKind::RateLimit => ProviderError::RateLimit { provider: "p".into(), message: "".into(), retry_after: None },
        ErrorKind::QuotaExceeded => ProviderError::QuotaExceeded { provider: "p".into(), message: "".into() },
        ErrorKind::ModelNotFound => ProviderError::ModelNotFound { provider: "p".into(), model: "m".into(), message: "".into() },
        ErrorKind::ConsentRequired => ProviderError::ConsentRequired { provider: "p".into() },
        ErrorKind::Network => ProviderError::Network { provider: "p".into(), message: "".into() },
        ErrorKind::Server => ProviderError::Server { provider: "p".into(), message: "".into() },
        ErrorKind::InvalidResponse => ProviderError::InvalidResponse { provider: "p".into(), message: "".into() },
        ErrorKind::Cancelled => ProviderError::Cancelled { provider: "p".into() },
        ErrorKind::Timeout => ProviderError::Timeout { provider: "p".into(), seconds: 30 },
    };
    for kind in [ErrorKind::RateLimit, ErrorKind::Network, ErrorKind::Server, ErrorKind::Timeout] {
        assert!(mk(kind).retryable(), "{kind:?} should be retryable");
    }
    for kind in [ErrorKind::Auth, ErrorKind::QuotaExceeded, ErrorKind::ModelNotFound, ErrorKind::ConsentRequired, ErrorKind::InvalidResponse, ErrorKind::Cancelled] {
        assert!(!mk(kind).retryable(), "{kind:?} should not be retryable");
    }
}

#[test]
fn headlines_are_distinct_and_stable() {
    let err = ProviderError::Auth { provider: "p".into(), message: "".into(), hint: "".into() };
    assert_eq!(err.headline(), "Authentication required");
    assert_eq!(
        ProviderError::RateLimit { provider: "p".into(), message: "".into(), retry_after: None }.headline(),
        "Rate limited"
    );
    assert_eq!(ProviderError::Timeout { provider: "p".into(), seconds: 30 }.headline(), "Timed out");
    assert_eq!(ProviderError::Cancelled { provider: "p".into() }.headline(), "Cancelled");
}

#[test]
fn error_messages_redact_secrets() {
    // Provider error bodies often echo the request, including keys.
    let body = r#"{"error":"invalid key sk-proj-abcdef1234567890 in Authorization: Bearer ghp_secrettoken1234567"}"#;
    let err = ProviderError::from_status("prov", status(401), body, None);
    let msg = err.to_string();
    assert!(!msg.contains("sk-proj-abcdef1234567890"), "sk key leaked: {msg}");
    assert!(!msg.contains("ghp_secrettoken1234567"), "ghp key leaked: {msg}");
    assert!(msg.contains("[REDACTED]"), "redaction marker expected: {msg}");

    // Long bodies are truncated at a char boundary.
    let long = "x".repeat(600);
    let err = ProviderError::from_status("prov", status(500), &long, None);
    let msg = err.to_string();
    assert!(msg.contains('…'), "truncation ellipsis expected");
    assert!(msg.len() < 600, "message should stay bounded");
}