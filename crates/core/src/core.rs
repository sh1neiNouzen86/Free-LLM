//! The shared service object: catalog, credentials, settings, chat.

use std::sync::Mutex;

use anyhow::Result;

use free_llm_catalog::{CatalogIndex, SearchFilter, embedded_catalog};
use free_llm_providers::request::{ChatRequest, ChatMessage};
use free_llm_providers::factory::{self, Adapter};
use free_llm_storage::{CredentialStore, Settings};

pub struct Core {
    catalog: CatalogIndex,
    credentials: CredentialStore,
    settings: Mutex<Settings>,
    /// Slug of the last provider a chat failed on, for diagnostics.
    last_error: Mutex<Option<String>>,
}

impl Core {
    pub fn new() -> Result<Self> {
        let catalog = CatalogIndex::new(embedded_catalog()?);
        Ok(Self {
            catalog,
            credentials: CredentialStore::open(),
            settings: Mutex::new(Settings::load().unwrap_or_default()),
            last_error: Mutex::new(None),
        })
    }

    /// Index of every catalog provider.
    pub fn providers(&self) -> Vec<free_llm_catalog::Provider> {
        self.catalog.providers().to_vec()
    }

    pub fn provider(&self, slug: &str) -> Option<free_llm_catalog::Provider> {
        self.catalog.provider(slug).cloned()
    }

    /// Models of one provider, as catalog entries.
    pub fn models(&self, slug: &str) -> Vec<free_llm_catalog::ProviderModel> {
        self.catalog
            .provider(slug)
            .map(|p| p.models.clone())
            .unwrap_or_default()
    }

    /// Full-text search across all catalog models.
    pub fn search(&self, query: &str) -> Vec<free_llm_catalog::ModelEntry> {
        self.catalog
            .search(query, SearchFilter::All)
    }

    /// Full-text search with an explicit filter (e.g. truly-free only).
    pub fn catalog_search(
        &self,
        query: &str,
        filter: SearchFilter,
    ) -> Vec<free_llm_catalog::ModelEntry> {
        self.catalog.search(query, filter)
    }

    pub fn settings(&self) -> Settings {
        self.settings.lock().unwrap().clone()
    }

    pub fn save_settings(&self, settings: &Settings) -> Result<()> {
        settings.save()?;
        *self.settings.lock().unwrap() = settings.clone();
        Ok(())
    }

    /// Store an API key for a provider in the OS credential store.
    /// The key never leaves this process except via provider HTTPS calls.
    pub fn set_key(&self, slug: &str, key: &str) -> Result<()> {
        self.credentials.set_key(slug, key)
    }

    pub fn delete_key(&self, slug: &str) -> Result<()> {
        self.credentials.delete_key(slug)
    }

    pub fn has_key(&self, slug: &str) -> bool {
        self.credentials.get_key(slug).ok().flatten().is_some()
            || self.catalog.provider(slug).map(|p| p.anonymous_key.is_some()).unwrap_or(false)
    }

    pub fn using_os_store(&self) -> bool {
        self.credentials.using_os_store()
    }

    /// Resolve the effective credential for a chat: stored key first, then a
    /// catalog-declared anonymous key. Never exposes the key to callers.
    fn resolve_key(&self, slug: &str) -> Option<String> {
        // A blank stored or catalog key means "no credential", not an empty
        // bearer token. Normalise here so adapters never see a Some("").
        let non_blank = |k: String| if k.trim().is_empty() { None } else { Some(k) };
        self.credentials
            .get_key(slug)
            .ok()
            .flatten()
            .and_then(non_blank)
            .or_else(|| {
                self.catalog
                    .provider(slug)
                    .and_then(|p| p.anonymous_key.clone())
                    .and_then(non_blank)
            })
    }

    /// Build a ready-to-stream adapter for a provider, with its credential.
    pub fn build_adapter(&self, slug: &str) -> Result<(Adapter, free_llm_catalog::Provider)> {
        let provider = self
            .catalog
            .provider(slug)
            .ok_or_else(|| anyhow::anyhow!("unknown provider '{slug}'"))?
            .clone();
        let key = self.resolve_key(slug);
        let settings = self.settings.lock().unwrap();
        let base = settings
            .base_url_override
            .as_deref()
            .filter(|_| settings.active_provider.as_deref() == Some(slug));
        let adapter = factory::build(&provider, base, key.as_deref())?;
        Ok((adapter, provider))
    }

    /// Start a streamed chat through the engine. Returns the event receiver
    /// plus a cancel handle. `history` may include a leading System message.
    pub async fn chat(
        &self,
        slug: &str,
        model: &str,
        history: Vec<ChatMessage>,
        temperature: Option<f32>,
        max_tokens: Option<u32>,
    ) -> Result<free_llm_inference::ChatStream> {
        let (adapter, provider) = self.build_adapter(slug)?;
        let engine = free_llm_inference::Engine::new();
        let req = ChatRequest {
            model: model.to_string(),
            messages: history,
            temperature,
            max_tokens,
        };
        let stream = engine.chat(adapter, provider.slug.clone(), None, req).await?;
        Ok(stream)
    }

    /// Probe a provider's endpoint (GET /models where the API allows).
    /// Returns Ok(()) on a reachable endpoint. Never returns key material.
    pub async fn test_connection(&self, slug: &str) -> Result<String> {
        let (adapter, provider) = self
            .build_adapter(slug)
            .map_err(|e| self.record_error(slug, &e))?;
        match tokio::time::timeout(
            std::time::Duration::from_secs(20),
            adapter.list_models(),
        )
        .await
        {
            Err(_) => {
                let e = anyhow::anyhow!("timed out after 20s");
                return Err(self.record_error(slug, &e));
            }
            Ok(Err(e)) => {
                let e = anyhow::anyhow!("{e:#}");
                return Err(self.record_error(slug, &e));
            }
            Ok(Ok(models)) => Ok(format!(
                "{} reachable; {} models listed",
                provider.name,
                models.len()
            )),
        }
    }

    fn record_error(&self, slug: &str, e: &anyhow::Error) -> anyhow::Error {
        let redacted = free_llm_storage::redact::redact(&format!("{e:#}"));
        *self.last_error.lock().unwrap() = Some(format!("{slug}: {redacted}"));
        anyhow::anyhow!("{redacted}")
    }
}

/// Redacted last-error diagnostic for the active provider, if any.
pub fn last_error(core: &Core) -> Option<String> {
    core.last_error.lock().unwrap().clone()
}
