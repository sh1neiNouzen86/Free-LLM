//! Free-LLM provider & model catalog.
//!
//! The catalog is the trusted source of provider identity, free-tier
//! classification, rate limits, and model availability. It ships with an
//! embedded snapshot (checked against official sources) and can optionally
//! refresh from the live catalog endpoints.
//!
//! External catalog content is untrusted input: everything is parsed
//! leniently, validated conservatively, and never executed.

pub mod types;
pub mod source;

#[cfg(feature = "live")]
pub mod live;

pub use types::*;

use anyhow::Result;

/// The embedded snapshot shipped with this binary.
pub fn embedded_catalog() -> Result<Catalog> {
    Catalog::from_json(EMBEDDED_SNAPSHOT.to_vec())
}

/// A catalog entry the running application can filter and search.
pub struct CatalogIndex {
    pub catalog: Catalog,
}

impl CatalogIndex {
    pub fn new(catalog: Catalog) -> Self {
        Self { catalog }
    }

    pub fn providers(&self) -> &[Provider] {
        &self.catalog.providers
    }

    pub fn provider(&self, slug: &str) -> Option<&Provider> {
        self.catalog.providers.iter().find(|p| p.slug == slug)
    }

    /// Flattened (provider, model) pairs for search and model browsing.
    pub fn entries(&self) -> Vec<ModelEntry> {
        let mut out = Vec::new();
        for p in &self.catalog.providers {
            for m in &p.models {
                out.push(ModelEntry {
                    provider_slug: p.slug.clone(),
                    provider_name: p.name.clone(),
                    free_tier: p.free_tier(),
                    verified: p.verified,
                    signup: p.signup(),
                    model: m.clone(),
                });
            }
        }
        out
    }

    /// Search across provider names, model ids and model display names.
    pub fn search(&self, query: &str, filter: SearchFilter) -> Vec<ModelEntry> {
        let q = query.trim().to_lowercase();
        self.entries()
            .into_iter()
            .filter(|e| match filter {
                SearchFilter::All => true,
                // Free-tier honesty: a credit-card gate is a payment
                // requirement, so such providers are never presented as
                // "truly free" even if the catalog lists a free tier.
                SearchFilter::TrulyFreeOnly => {
                    e.free_tier == FreeTier::TrulyFree
                        && e.signup != SignupRequirement::CreditCard
                }
            })
            .filter(|e| {
                q.is_empty()
                    || e.provider_name.to_lowercase().contains(&q)
                    || e.provider_slug.to_lowercase().contains(&q)
                    || e.model.effective_id().to_lowercase().contains(&q)
                    || e.model.name.as_deref().unwrap_or("").to_lowercase().contains(&q)
            })
            .collect()
    }
}

/// One (provider, model) pair ready for UI display.
#[derive(Debug, Clone)]
pub struct ModelEntry {
    pub provider_slug: String,
    pub provider_name: String,
    pub free_tier: FreeTier,
    pub verified: bool,
    pub signup: SignupRequirement,
    pub model: ProviderModel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchFilter {
    All,
    TrulyFreeOnly,
}

pub const EMBEDDED_SNAPSHOT: &[u8] = include_bytes!("../data/providers.json");

/// Validate a user-supplied base URL before it is used for any request.
///
/// Rules (SSRF / safety hardening):
/// - must parse as an absolute http(s) URL
/// - https is required for anything that is not loopback
/// - no user-info (`user:pass@`) components
pub fn validate_base_url(url: &str) -> Result<()> {
    let parsed = url::Url::parse(url)?;
    let host = parsed.host_str().ok_or_else(|| anyhow::anyhow!("URL has no host"))?;
    let loopback = matches!(host, "localhost" | "127.0.0.1" | "::1");
    if parsed.scheme() != "https" && !loopback {
        anyhow::bail!("non-loopback endpoints must use https: {url}");
    }
    if parsed.password().is_none() && parsed.username().is_empty() {
        return Ok(());
    }
    anyhow::bail!("credentials in URLs are not accepted; configure them separately")
}