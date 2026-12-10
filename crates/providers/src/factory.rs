//! Adapter factory: pick the right adapter for a catalog provider + user config.

use anyhow::Result;

use crate::anthropic::AnthropicAdapter;
use crate::ollama::OllamaAdapter;
use crate::openai_compat::OpenAiCompatAdapter;

/// How a provider should be talked to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdapterKind {
    OpenAiCompat,
    Anthropic,
    Ollama,
    /// Web-chat-only provider: no API access. The app links out instead.
    WebChatOnly,
}

/// Decide the adapter for a provider, given its catalog entry, optional
/// user base-URL override, and optional user API key.
pub fn adapter_kind(provider: &free_llm_catalog::Provider) -> AdapterKind {
    use free_llm_catalog::ProviderKind;
    match provider.kind {
        ProviderKind::Local if provider.slug == "ollama" => AdapterKind::Ollama,
        ProviderKind::Local if provider.slug == "lm-studio" || provider.slug == "text-generation-webui" => {
            // Both speak OpenAI-compatible HTTP on localhost.
            AdapterKind::OpenAiCompat
        }
        ProviderKind::Local => AdapterKind::WebChatOnly,
        ProviderKind::Api | ProviderKind::Proxy | ProviderKind::Unknown => {
            if provider.slug == "anthropic" || provider.name.to_lowercase().contains("anthropic") {
                AdapterKind::Anthropic
            } else if provider.openai_compatible {
                AdapterKind::OpenAiCompat
            } else {
                AdapterKind::WebChatOnly
            }
        }
    }
}

/// Build a ready-to-use adapter.
///
/// `api_key` is only attached for the provider it belongs to; callers must
/// never pass a key across providers.
pub fn build(
    provider: &free_llm_catalog::Provider,
    base_url_override: Option<&str>,
    api_key: Option<&str>,
) -> Result<Adapter> {
    // Decide the kind first: web-chat-only providers must report the friendly
    // "no API access" message even when they also lack an endpoint.
    match adapter_kind(provider) {
        AdapterKind::WebChatOnly => Err(anyhow::anyhow!(
            "{} has no API access; open its website to chat in the browser",
            provider.name
        )),
        kind => {
            let base = provider
                .effective_base_url(base_url_override)
                .ok_or_else(|| anyhow::anyhow!("provider {} has no endpoint", provider.slug))?;
            match kind {
                AdapterKind::OpenAiCompat => Ok(Adapter::OpenAi(OpenAiCompatAdapter::new(
                    &provider.slug,
                    base,
                    api_key.map(|s| s.to_string()),
                )?)),
                AdapterKind::Anthropic => {
                    let key = api_key.ok_or_else(|| {
                        anyhow::anyhow!("provider {} requires an API key", provider.slug)
                    })?;
                    Ok(Adapter::Anthropic(AnthropicAdapter::new(&provider.slug, base, key)?))
                }
                AdapterKind::Ollama => Ok(Adapter::Ollama(OllamaAdapter::new(&provider.slug, base)?)),
                // Handled above.
                AdapterKind::WebChatOnly => unreachable!("webchat handled before endpoint check"),
            }
        }
    }
}

pub enum Adapter {
    OpenAi(OpenAiCompatAdapter),
    Anthropic(AnthropicAdapter),
    Ollama(OllamaAdapter),
}

impl Adapter {
    pub async fn stream_chat(
        &self,
        req: &crate::request::ChatRequest,
        tx: tokio::sync::mpsc::UnboundedSender<crate::request::ChatEvent>,
    ) -> Result<()> {
        match self {
            Adapter::OpenAi(a) => a.stream_chat(req, tx).await,
            Adapter::Anthropic(a) => a.stream_chat(req, tx).await,
            Adapter::Ollama(a) => a.stream_chat(req, tx).await,
        }
    }

    pub async fn list_models(&self) -> Result<Vec<String>> {
        match self {
            Adapter::OpenAi(a) => a.list_models().await,
            Adapter::Anthropic(_) => Ok(vec![]),
            Adapter::Ollama(a) => a.list_models().await,
        }
    }
}