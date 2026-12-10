//! Storage integration tests: secret redaction, URL sanitisation, and the
//! settings round-trip (config file in a private state directory).

use std::sync::Mutex;

/// Serialises tests that override XDG_STATE_HOME so they cannot race.
static ENV_LOCK: Mutex<()> = Mutex::new(());

fn temp_state_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("free-llm-storage-test-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp state dir");
    std::env::set_var("XDG_STATE_HOME", &dir);
    dir
}

#[test]
fn redact_hides_common_secret_shapes() {
    use free_llm_storage::redact::redact;

    let secret = "sk-ant-api03-supersecretvalue123456789";
    let out = redact(&format!("Authorization: Bearer {secret}"));
    assert!(out.contains("[REDACTED]"), "bearer token leaked: {out}");
    assert!(!out.contains(secret), "bearer token leaked: {out}");

    let out = redact(&format!("key={secret}"));
    assert!(out.contains("[REDACTED]"), "key= leaked: {out}");
    assert!(!out.contains(secret));

    // Ordinary text must survive untouched.
    let plain = "The quick brown fox jumps over 471 lazy dogs.";
    assert_eq!(redact(plain), plain);
}

#[test]
fn redact_url_strips_userinfo() {
    use free_llm_storage::redact::redact_url;

    let url = "https://user:hunter2@api.example.com/v1/chat";
    let out = redact_url(url);
    assert!(!out.contains("hunter2"), "password leaked: {out}");
    assert!(!out.contains("user@"), "username leaked: {out}");
    assert!(out.contains("api.example.com"), "host must survive: {out}");

    // A clean URL passes through unchanged.
    let clean = "https://text.pollinations.ai/openai";
    assert_eq!(redact_url(clean), clean);
}

#[test]
fn settings_round_trip_in_private_state_dir() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = temp_state_dir("settings");

    let mut settings = free_llm_storage::Settings::load().expect("load defaults");
    settings.active_provider = Some("pollinations-ai".into());
    settings.active_model = Some("openai".into());
    settings.temperature = Some(0.7);
    settings.max_tokens = Some(1024);
    settings.save().expect("save settings");

    let reloaded = free_llm_storage::Settings::load().expect("reload settings");
    assert_eq!(reloaded.active_provider.as_deref(), Some("pollinations-ai"));
    assert_eq!(reloaded.active_model.as_deref(), Some("openai"));
    assert_eq!(reloaded.temperature, Some(0.7));
    assert_eq!(reloaded.max_tokens, Some(1024));
    assert_eq!(reloaded.schema_version, settings.schema_version);

    // The state dir must be owner-only on unix.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let inner = dir.join("free-llm");
        let mode = std::fs::metadata(&inner).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700, "state dir must be 0700, got {mode:o}");
        let cfg_mode = std::fs::metadata(inner.join("config.json"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(cfg_mode & 0o777, 0o600, "config must be 0600, got {cfg_mode:o}");
    }

    let _ = std::fs::remove_dir_all(&dir);
}