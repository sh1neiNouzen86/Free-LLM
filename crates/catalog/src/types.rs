//! Catalog data types. Mirrors the Free-LLM catalog JSON schema (schema_version 2)
//! while tolerating older/unknown fields, and classifies free tiers strictly.

use serde::{Deserialize, Serialize};

/// Full catalog document.
#[derive(Debug, Clone, Deserialize)]
pub struct Catalog {
    #[serde(default)]
    pub schema_version: u32,
    #[serde(default)]
    pub generated_at: Option<String>,
    #[serde(default)]
    pub updated_at: Option<String>,
    #[serde(default)]
    pub provider_count: usize,
    #[serde(default)]
    pub model_count: usize,
    pub providers: Vec<Provider>,
}

impl Catalog {
    pub fn from_json(bytes: Vec<u8>) -> anyhow::Result<Self> {
        let catalog: Catalog = serde_json::from_slice(&bytes)?;
        catalog.validate()?;
        Ok(catalog)
    }

    /// Conservative validation of untrusted catalog data. Rejects documents
    /// with structurally impossible content; unknown extra fields are ignored.
    fn validate(&self) -> anyhow::Result<()> {
        if self.providers.is_empty() {
            anyhow::bail!("catalog contains no providers");
        }
        let mut seen = std::collections::HashSet::new();
        for p in &self.providers {
            if p.slug.is_empty() || !p.slug.chars().all(|c| c.is_ascii_lowercase() || c == '-' || c == '_' || c.is_ascii_digit()) {
                anyhow::bail!("invalid provider slug: {:?}", p.slug);
            }
            if !seen.insert(p.slug.clone()) {
                anyhow::bail!("duplicate provider slug: {}", p.slug);
            }
        }
        Ok(())
    }

    pub fn total_models(&self) -> usize {
        self.providers.iter().map(|p| p.models.len()).sum()
    }
}

/// How a provider's free access works. Classification is deliberately strict:
/// promotional credits are NOT "free", and expired/unknown tiers are flagged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FreeTier {
    /// Genuinely free with no expiry and no payment requirement.
    TrulyFree,
    /// Limited-time promotional credits; not permanent free access.
    TrialCredits,
    /// Free access has ended or is unclear; do not present as free.
    Expired,
    /// Classification unknown; treat as unverified.
    #[default]
    Unknown,
}

impl FreeTier {
    pub fn label(&self) -> &'static str {
        match self {
            FreeTier::TrulyFree => "free",
            FreeTier::TrialCredits => "trial credits",
            FreeTier::Expired => "expired",
            FreeTier::Unknown => "unknown",
        }
    }

    /// Is this provider eligible for use right now without any payment?
    pub fn is_usable_free(&self) -> bool {
        matches!(self, FreeTier::TrulyFree | FreeTier::TrialCredits)
    }
}

/// What a user must do before they can use the provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignupRequirement {
    No,
    Registration,
    PhoneVerification,
    CreditCard,
    ApiKey,
    #[default]
    Unknown,
}

/// How the provider is accessed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "PascalCase")]
pub enum ProviderKind {
    Api,
    Proxy,
    Local,
    #[default]
    Unknown,
}

/// Lenient parsing: the embedded snapshot (and upstream catalogs) write
/// "API"/"api", so match case-insensitively; anything unrecognized degrades
/// to Unknown rather than failing the whole catalog load.
impl<'de> serde::Deserialize<'de> for ProviderKind {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Ok(match s.to_ascii_lowercase().as_str() {
            "api" => ProviderKind::Api,
            "proxy" => ProviderKind::Proxy,
            "local" => ProviderKind::Local,
            _ => ProviderKind::Unknown,
        })
    }
}

/// One model offered by a provider.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ProviderModel {
    /// Model identifier. Some catalogs leave this null and provide the
    /// identifier under `key` instead; see [`ProviderModel::effective_id`].
    #[serde(default)]
    pub id: Option<String>,
    /// Alternate identifier (provider model slug) used when `id` is absent.
    #[serde(default)]
    pub key: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    /// Human-readable context window ("200k", "1M", "Unknown", "Local", ...).
    #[serde(default)]
    pub context: Option<String>,
    #[serde(default)]
    pub context_tokens: Option<u64>,
    /// "chat", "completion", etc.
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub vision: bool,
}

impl ProviderModel {
    /// The identifier to use for display and inference: `id`, falling back to
    /// `key`, then the empty string. Never panics on a malformed catalog.
    pub fn effective_id(&self) -> &str {
        self.id.as_deref()
            .or(self.key.as_deref())
            .unwrap_or("")
    }

    pub fn display_name(&self) -> &str {
        match self.name.as_deref() {
            Some(name) => name,
            None => self.effective_id(),
        }
    }
}

/// A provider entry from the catalog.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Provider {
    pub slug: String,
    pub name: String,
    #[serde(rename = "type", default)]
    pub kind: ProviderKind,
    /// Free-LLM provider page (documentation / signup guide).
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub website: Option<String>,
    #[serde(default)]
    pub base_url: Option<String>,
    #[serde(default)]
    pub free_tier: FreeTierField,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub signup_requirement: SignupField,
    /// Whether Free-LLM has verified this entry against official sources.
    #[serde(default)]
    pub verified: bool,
    #[serde(default)]
    pub rate_limit: Option<String>,
    #[serde(default)]
    pub daily_limit: Option<String>,
    #[serde(default)]
    pub credits: Option<String>,
    #[serde(default)]
    pub credits_duration: Option<String>,
    #[serde(default)]
    pub openai_compatible: bool,
    #[serde(default)]
    pub openai_base_url: Option<String>,
    /// Extra configuration values the provider needs (e.g. "account_id").
    #[serde(default)]
    pub needs: Vec<String>,
    /// An officially published anonymous/no-key credential, if any.
    #[serde(default)]
    pub anonymous_key: Option<String>,
    #[serde(default)]
    pub key_help_url: Option<String>,
    #[serde(default)]
    pub models: Vec<ProviderModel>,
}

/// Lenient free-tier parsing: unknown strings degrade to Unknown, never to TrulyFree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FreeTierField(pub FreeTier);

impl<'de> Deserialize<'de> for FreeTierField {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Ok(FreeTierField(match s.as_str() {
            "truly_free" => FreeTier::TrulyFree,
            "trial_credits" | "trial" => FreeTier::TrialCredits,
            "expired" => FreeTier::Expired,
            _ => FreeTier::Unknown,
        }))
    }
}

impl Serialize for FreeTierField {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.0.label())
    }
}

/// Lenient signup-requirement parsing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SignupField(pub SignupRequirement);

impl<'de> Deserialize<'de> for SignupField {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Ok(SignupField(match s.as_str() {
            "no" => SignupRequirement::No,
            "registration" => SignupRequirement::Registration,
            "phone_verification" => SignupRequirement::PhoneVerification,
            "credit_card" => SignupRequirement::CreditCard,
            "api_key" => SignupRequirement::ApiKey,
            _ => SignupRequirement::Unknown,
        }))
    }
}

impl Serialize for SignupField {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(match self.0 {
            SignupRequirement::No => "no",
            SignupRequirement::Registration => "registration",
            SignupRequirement::PhoneVerification => "phone_verification",
            SignupRequirement::CreditCard => "credit_card",
            SignupRequirement::ApiKey => "api_key",
            SignupRequirement::Unknown => "unknown",
        })
    }
}

impl Provider {
    pub fn free_tier(&self) -> FreeTier {
        self.free_tier.0
    }
    pub fn signup(&self) -> SignupRequirement {
        self.signup_requirement.0
    }

    /// The endpoint to talk to: user override > openai_base_url > base_url.
    pub fn effective_base_url<'a>(&'a self, override_url: Option<&'a str>) -> Option<&'a str> {
        override_url
            .or(self.openai_base_url.as_deref())
            .or(self.base_url.as_deref())
    }

    /// Can this provider be used without any account or key at all?
    pub fn anonymous_usable(&self) -> bool {
        self.signup() == SignupRequirement::No
            && self.free_tier().is_usable_free()
            && (self.anonymous_key.is_some() || self.openai_compatible)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_embedded_snapshot() {
        let c = crate::embedded_catalog().unwrap();
        assert!(c.providers.len() > 50, "expected a large catalog, got {}", c.providers.len());
        assert!(c.total_models() > 200);
        // Spot-check a well-known provider.
        let or = c.providers.iter().find(|p| p.slug == "openrouter").expect("openrouter");
        assert_eq!(or.free_tier(), FreeTier::TrulyFree);
        assert!(or.models.iter().any(|m| m.effective_id().ends_with(":free")));
    }

    #[test]
    fn unknown_free_tier_is_not_truly_free() {
        let json = r#"{"providers":[{"slug":"x","name":"X","free_tier":"forever_free","models":[]}]}"#;
        let c: Catalog = serde_json::from_str(json).unwrap();
        assert_eq!(c.providers[0].free_tier(), FreeTier::Unknown);
        assert!(!c.providers[0].free_tier().is_usable_free());
    }

    #[test]
    fn rejects_duplicate_slugs() {
        let json = r#"{"providers":[
            {"slug":"a","name":"A","models":[]},
            {"slug":"a","name":"A2","models":[]}]}"#;
        assert!(Catalog::from_json(json.as_bytes().to_vec()).is_err());
    }

    /// Build a single-provider catalog from loose JSON for focused assertions.
    fn one_provider(json: &str) -> Provider {
        // Tests focus on a single field; fill in the other required ones.
        let mut obj = serde_json::from_str::<serde_json::Value>(json)
            .unwrap()
            .as_object()
            .unwrap()
            .clone();
        obj.entry("name")
            .or_insert(serde_json::Value::String("Test provider".into()));
        let doc = serde_json::json!({ "providers": [obj] });
        let c: Catalog = serde_json::from_value(doc).unwrap();
        assert_eq!(c.providers.len(), 1);
        c.providers.into_iter().next().unwrap()
    }

    #[test]
    fn free_tier_usability_matrix() {
        // Genuinely free and promotional credits are usable right now...
        assert!(FreeTier::TrulyFree.is_usable_free());
        assert!(FreeTier::TrialCredits.is_usable_free());
        // ...but expired and unknown must never be presented as free access.
        assert!(!FreeTier::Expired.is_usable_free());
        assert!(!FreeTier::Unknown.is_usable_free());
        assert_eq!(FreeTier::default(), FreeTier::Unknown);
    }

    #[test]
    fn free_tier_labels_distinguish_promotional_from_permanent() {
        // Honesty guarantee: "trial credits" must never read as "free".
        assert_eq!(FreeTier::TrulyFree.label(), "free");
        assert_eq!(FreeTier::TrialCredits.label(), "trial credits");
        assert_eq!(FreeTier::Expired.label(), "expired");
        assert_ne!(FreeTier::TrialCredits.label(), FreeTier::TrulyFree.label());
    }

    #[test]
    fn lenient_free_tier_parsing_never_upgrades() {
        // "trial" maps to TrialCredits; anything unrecognized degrades to Unknown.
        assert_eq!(one_provider(r#"{"slug":"x","free_tier":"trial"}"#).free_tier(), FreeTier::TrialCredits);
        assert_eq!(one_provider(r#"{"slug":"x","free_tier":"trial_credits"}"#).free_tier(), FreeTier::TrialCredits);
        assert_eq!(one_provider(r#"{"slug":"x","free_tier":"forever_free"}"#).free_tier(), FreeTier::Unknown);
        assert_eq!(one_provider(r#"{"slug":"x","free_tier":""}"#).free_tier(), FreeTier::Unknown);
        // Missing field defaults to Unknown, not TrulyFree.
        assert_eq!(one_provider(r#"{"slug":"x"}"#).free_tier(), FreeTier::Unknown);
    }

    #[test]
    fn anonymous_usable_matrix() {
        // No signup + usable tier + (key or openai-compatible) => usable.
        assert!(one_provider(r#"{"slug":"p","free_tier":"truly_free","signup_requirement":"no","openai_compatible":true}"#).anonymous_usable());
        assert!(one_provider(r#"{"slug":"p","free_tier":"trial_credits","signup_requirement":"no","anonymous_key":"anon"}"#).anonymous_usable());
        // Expired or unknown tier => never usable anonymously.
        assert!(!one_provider(r#"{"slug":"p","free_tier":"expired","signup_requirement":"no","openai_compatible":true}"#).anonymous_usable());
        // Unrecognized tier degrades to Unknown => not usable.
        assert!(!one_provider(r#"{"slug":"p","free_tier":"forever_free","signup_requirement":"no","anonymous_key":"anon","openai_compatible":true}"#).anonymous_usable());
        // Requires signup => not anonymous.
        assert!(!one_provider(r#"{"slug":"p","free_tier":"truly_free","signup_requirement":"registration","anonymous_key":"anon","openai_compatible":true}"#).anonymous_usable());
        assert!(!one_provider(r#"{"slug":"p","free_tier":"truly_free","signup_requirement":"api_key","openai_compatible":true}"#).anonymous_usable());
        // No key and not openai-compatible => nothing to authenticate with.
        assert!(!one_provider(r#"{"slug":"p","free_tier":"truly_free","signup_requirement":"no","openai_compatible":false}"#).anonymous_usable());
    }

    #[test]
    fn search_truly_free_only_excludes_trial_and_expired() {
        let idx = crate::CatalogIndex::new(crate::embedded_catalog().unwrap());
        let all = idx.search("", crate::SearchFilter::All);
        let free_only = idx.search("", crate::SearchFilter::TrulyFreeOnly);
        assert!(free_only.len() < all.len(), "TrulyFreeOnly should be a strict subset");
        assert!(free_only.iter().all(|e| e.free_tier == FreeTier::TrulyFree));
        assert!(all.iter().any(|e| e.free_tier == FreeTier::TrulyFree), "embedded catalog should have some TrulyFree");
    }

    #[test]
    fn search_matches_provider_and_model_names() {
        let idx = crate::CatalogIndex::new(crate::embedded_catalog().unwrap());
        // A known provider token should return entries.
        let hits = idx.search("llama", crate::SearchFilter::All);
        assert!(!hits.is_empty(), "searching 'llama' should match something");
        // An empty query returns everything.
        assert_eq!(idx.search("", crate::SearchFilter::All).len(), idx.entries().len());
        // A nonsense query returns nothing.
        assert!(idx.search("zzq-not-a-model-xyz", crate::SearchFilter::All).is_empty());
    }

    #[test]
    fn effective_base_url_prefers_override_then_openai_then_base() {
        let p = one_provider(
            r#"{"slug":"p","base_url":"https://base.example","openai_base_url":"https://oai.example"}"#,
        );
        assert_eq!(p.effective_base_url(None), Some("https://oai.example"));
        assert_eq!(p.effective_base_url(Some("https://override.example")), Some("https://override.example"));
        let no_oai = one_provider(r#"{"slug":"p","base_url":"https://base.example"}"#);
        assert_eq!(no_oai.effective_base_url(None), Some("https://base.example"));
        let none = one_provider(r#"{"slug":"p"}"#);
        assert_eq!(none.effective_base_url(None), None);
    }
}