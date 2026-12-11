//! Factory tests: which adapter a provider resolves to, and the failure
//! paths (WebChatOnly, missing endpoint, missing key) that must fail with
//! clear, user-facing errors.

use free_llm_catalog::Provider;
use free_llm_providers::factory::{self, Adapter, AdapterKind};

fn provider(json: &str) -> Provider {
    serde_json::from_str(json).expect("provider fixture parses")
}

#[test]
fn adapter_kind_matrix() {
    // Ollama is the only local slug with a native adapter.
    let ollama = provider(r#"{"slug":"ollama","name":"Ollama","type":"local"}"#);
    assert_eq!(factory::adapter_kind(&ollama), AdapterKind::Ollama);

    // lm-studio / text-generation-webui speak OpenAI-compatible HTTP locally.
    let lm = provider(r#"{"slug":"lm-studio","name":"LM Studio","type":"local"}"#);
    assert_eq!(factory::adapter_kind(&lm), AdapterKind::OpenAiCompat);
    let tgw = provider(r#"{"slug":"text-generation-webui","name":"TG WebUI","type":"local"}"#);
    assert_eq!(factory::adapter_kind(&tgw), AdapterKind::OpenAiCompat);
    let other_local = provider(r#"{"slug":"llamacpp","name":"llama.cpp","type":"local"}"#);
    assert_eq!(factory::adapter_kind(&other_local), AdapterKind::WebChatOnly);

    // OpenAI-compatible API providers (catalog writes "API", parsed leniently).
    let oai = provider(r#"{"slug":"x","name":"X","type":"API","openai_compatible":true}"#);
    assert_eq!(factory::adapter_kind(&oai), AdapterKind::OpenAiCompat);

    // Anthropic by slug or by name.
    let anthropic = provider(r#"{"slug":"anthropic","name":"Anthropic","type":"API"}"#);
    assert_eq!(factory::adapter_kind(&anthropic), AdapterKind::Anthropic);
    let by_name = provider(r#"{"slug":"some-anthropic-reseller","name":"My Anthropic Proxy","type":"API"}"#);
    assert_eq!(factory::adapter_kind(&by_name), AdapterKind::Anthropic);

    // Unknown kind, or API without openai_compatible and without Anthropic:
    // link out instead of guessing at an endpoint.
    let unknown = provider(r#"{"slug":"u","name":"U"}"#);
    assert_eq!(factory::adapter_kind(&unknown), AdapterKind::WebChatOnly);
    let plain_api = provider(r#"{"slug":"p","name":"P","type":"API"}"#);
    assert_eq!(factory::adapter_kind(&plain_api), AdapterKind::WebChatOnly);
}

#[test]
fn build_rejects_webchat_and_missing_endpoint() {
    let webchat = provider(r#"{"slug":"some-site","name":"Some Site","type":"website"}"#);
    let err = match factory::build(&webchat, None, None) {
        Err(e) => e,
        Ok(_) => panic!("webchat provider must not build"),
    };
    let msg = err.to_string();
    assert!(msg.contains("no API access"), "friendly message expected: {msg}");
    assert!(msg.contains("Some Site"), "message should name the provider: {msg}");

    let no_endpoint = provider(r#"{"slug":"x","name":"X","type":"API","openai_compatible":true}"#);
    let err = match factory::build(&no_endpoint, None, None) {
        Err(e) => e,
        Ok(_) => panic!("provider without endpoint must not build"),
    };
    assert!(err.to_string().contains("no endpoint"), "missing endpoint expected: {err}");

    // Anthropic without a key fails clearly.
    let anthropic = provider(r#"{"slug":"anthropic","name":"Anthropic","type":"API","base_url":"https://api.anthropic.com"}"#);
    let err = match factory::build(&anthropic, None, None) {
        Err(e) => e,
        Ok(_) => panic!("anthropic without key must not build"),
    };
    assert!(err.to_string().contains("requires an API key"), "{err}");

    // A usable provider builds successfully.
    let ok = provider(r#"{"slug":"x","name":"X","type":"API","openai_compatible":true,"base_url":"https://api.example/v1"}"#);
    let built = factory::build(&ok, None, None);
    assert!(matches!(built, Ok(Adapter::OpenAi(_))), "usable provider should build");
}