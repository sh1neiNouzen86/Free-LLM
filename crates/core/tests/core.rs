//! Core integration tests: catalog access, search filters, credential
//! resolution, adapter building, and settings persistence.
//!
//! Everything runs against the embedded catalog snapshot and a throwaway
//! config directory — no network, no real credentials, no user config touched.

use std::sync::Mutex;

use free_llm_catalog::SearchFilter;
use free_llm_providers::factory::AdapterKind;
use free_llm_storage::Settings;

/// Serialises the whole suite and pins XDG dirs to a temp location so the
/// tests can neither race each other nor touch the developer's real config.
static SUITE: Mutex<()> = Mutex::new(());

fn temp_config_dir() -> tempfile_dir::Dir {
    tempfile_dir::Dir::new()
}

mod tempfile_dir {
    use std::path::PathBuf;

    pub struct Dir {
        path: PathBuf,
    }

    impl Dir {
        pub fn new() -> Self {
            let path = std::env::temp_dir().join(format!("free-llm-core-test-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).expect("create temp config dir");
            Self { path }
        }
        pub fn path(&self) -> &std::path::Path {
            &self.path
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }
}

#[test]
fn core_end_to_end() {
    let _guard = SUITE.lock().unwrap_or_else(|e| e.into_inner());

    // Isolate config/state dirs for this process.
    let dir = temp_config_dir();
    std::env::set_var("XDG_CONFIG_HOME", dir.path().join("config"));
    std::env::set_var("XDG_DATA_HOME", dir.path().join("data"));
    std::env::set_var("XDG_STATE_HOME", dir.path().join("state"));
    std::env::set_var("XDG_RUNTIME_DIR", dir.path().join("run"));
    std::fs::create_dir_all(dir.path().join("run")).unwrap();

    let core = free_llm_core::Core::new().expect("core constructs headlessly");

    // --- Catalog ---
    let providers = core.providers();
    assert!(providers.len() >= 80, "catalog should ship ~88 providers, got {}", providers.len());
    assert!(core.provider("aethercomputee").is_some(), "known provider missing");
    assert!(core.provider("definitely-not-a-provider").is_none());

    let models = core.models("aethercomputee");
    assert!(!models.is_empty(), "provider should have models");

    // --- Search ---
    let all = core.search("llama");
    assert!(!all.is_empty(), "llama should match something");
    let free_only = core.catalog_search("llama", SearchFilter::TrulyFreeOnly);
    assert!(free_only.len() <= all.len());
    for entry in &free_only {
        assert_eq!(entry.free_tier, free_llm_catalog::FreeTier::TrulyFree);
    }

    // --- Credentials ---
    assert!(!core.has_key("definitely-not-a-provider"), "unknown provider has no key");
    // The embedded catalog ships no anonymous keys, so no provider is usable
    // out of the box unless a stored key exists.
    assert!(!core.has_key("aethercomputee"));

    // --- Adapter building ---
    let err = match core.build_adapter("definitely-not-a-provider") {
        Err(e) => e,
        Ok(_) => panic!("unknown provider must not build"),
    };
    assert!(err.to_string().contains("unknown provider"));

    // A WebChatOnly provider must fail with a friendly message, not panic.
    let webchat = providers
        .iter()
        .find(|p| free_llm_providers::factory::adapter_kind(p) == AdapterKind::WebChatOnly)
        .cloned();
    if let Some(p) = webchat {
        let err = match core.build_adapter(&p.slug) {
            Err(e) => e,
            Ok(_) => panic!("webchat provider must not build"),
        };
        assert!(
            err.to_string().contains("no API access"),
            "webchat provider should explain it links out instead: {err}"
        );
    }

    // --- Settings persistence ---
    let mut settings = core.settings();
    settings.temperature = Some(0.42);
    settings.active_provider = Some("aethercomputee".into());
    core.save_settings(&settings).expect("save settings");

    let reloaded = free_llm_core::Core::new().expect("core reopens");
    let s = reloaded.settings();
    assert_eq!(s.temperature, Some(0.42));
    assert_eq!(s.active_provider.as_deref(), Some("aethercomputee"));

    // base_url_override applies to the provider being built.
    let mut settings2 = s.clone();
    settings2.base_url_override = Some("http://127.0.0.1:9".into());
    reloaded.save_settings(&settings2).unwrap();
    match reloaded.build_adapter("aethercomputee") {
        Ok((_adapter, provider)) => assert_eq!(provider.slug, "aethercomputee"),
        Err(e) => panic!("build should succeed: {e}"),
    }

    // --- Socket helpers (same module the IPC server uses) ---
    let path = free_llm_core::socket::socket_path().expect("socket path resolves");
    assert!(path.to_string_lossy().contains("free-llm-ipc.sock"));

    // Stale socket file (nothing listening) gets removed by the helper.
    let stale = dir.path().join("run").join("stale-test.sock");
    std::fs::write(&stale, b"").unwrap();
    // remove_if_stale is async; run it on a tiny runtime.
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    rt.block_on(free_llm_core::socket::remove_if_stale(&stale));
    assert!(!stale.exists(), "stale socket file should be removed");

    // Permissions are tightened to 0600.
    std::fs::write(&stale, b"").unwrap();
    free_llm_core::socket::restrict_permissions(&stale);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&stale).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }
}

#[test]
fn settings_default_roundtrip() {
    let _guard = SUITE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = temp_config_dir();
    std::env::set_var("XDG_CONFIG_HOME", dir.path().join("config"));

    let settings = Settings::load().unwrap_or_default();
    assert_eq!(settings.schema_version, 1);
    assert!(settings.active_provider.is_none());
    settings.save().expect("default settings save");
    assert!(Settings::load().is_ok(), "saved settings load back");
}