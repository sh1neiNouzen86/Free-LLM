//! Where catalog snapshots come from.

/// The canonical published source of the catalog (official free-llm-data repo).
/// Fetched only over https, with a size cap and timeout; content is validated
/// by the same parser as the embedded snapshot.
pub const LIVE_CATALOG_URL: &str =
    "https://raw.githubusercontent.com/free-llm/free-llm-data/main/providers.json";

/// Fallback mirror used if the primary is unreachable.
pub const LIVE_CATALOG_FALLBACK_URL: &str =
    "https://free-llm.com/catalog.json";

/// Maximum accepted catalog size (10 MiB). Larger payloads are rejected.
pub const MAX_CATALOG_BYTES: usize = 10 * 1024 * 1024;

/// Provenance of the catalog currently loaded.
#[derive(Debug, Clone)]
pub struct CatalogSource {
    pub kind: SourceKind,
    pub url: Option<String>,
    pub fetched_at: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceKind {
    Embedded,
    Live,
}