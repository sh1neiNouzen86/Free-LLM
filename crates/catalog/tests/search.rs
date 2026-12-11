//! Catalog integration tests: embedded snapshot integrity, search behaviour,
//! and endpoint validation (SSRF hardening).

use free_llm_catalog::{CatalogIndex, FreeTier, SearchFilter, embedded_catalog, validate_base_url};

fn index() -> CatalogIndex {
    CatalogIndex::new(embedded_catalog().expect("embedded catalog parses"))
}

#[test]
fn embedded_catalog_is_substantial_and_parseable() {
    let idx = index();
    let providers = idx.providers();
    assert!(providers.len() >= 50, "expected a real provider list, got {}", providers.len());
    let entries = idx.entries();
    assert!(entries.len() >= providers.len(), "every provider should contribute models");
    // The raw catalog reflects third-party classifications, so it may list
    // card-gated providers under a free tier; the honesty enforcement lives
    // in the TrulyFreeOnly search filter (asserted below).
}

#[test]
fn provider_lookup_by_slug() {
    let idx = index();
    assert!(idx.provider("pollinations-ai").is_some());
    assert!(idx.provider("definitely-not-a-real-provider").is_none());
}

#[test]
fn search_matches_provider_and_model_names() {
    let idx = index();
    let hits = idx.search("pollinations", SearchFilter::All);
    assert!(!hits.is_empty(), "provider name search should match");
    assert!(hits.iter().all(|e| e.provider_slug == "pollinations-ai"));

    let by_model = idx.search("gpt-oss", SearchFilter::All);
    assert!(!by_model.is_empty(), "model id search should match");
}

#[test]
fn empty_query_returns_everything() {
    let idx = index();
    let all = idx.search("", SearchFilter::All);
    assert_eq!(all.len(), idx.entries().len());
}

#[test]
fn nonsense_query_returns_nothing() {
    let idx = index();
    assert!(idx.search("zzqx-not-a-model-zzqx", SearchFilter::All).is_empty());
}

#[test]
fn truly_free_filter_excludes_paid_and_expired() {
    let idx = index();
    let filtered = idx.search("", SearchFilter::TrulyFreeOnly);
    assert!(!filtered.is_empty(), "catalog should contain genuinely free providers");
    assert!(filtered.iter().all(|e| e.free_tier == FreeTier::TrulyFree));
    // Free-tier honesty: credit-card-gated providers must never appear in
    // the truly-free results, even when the catalog lists a free tier.
    assert!(
        !filtered.iter().any(|e| e.provider_slug == "axforge"),
        "axforge requires a credit card and must not be presented as truly free"
    );
    assert!(
        filtered.iter().all(|e| e.signup != free_llm_catalog::SignupRequirement::CreditCard),
        "truly-free filter leaked a credit-card-gated provider"
    );
    // Filtering must be a strict subset of the unfiltered set.
    let all = idx.search("", SearchFilter::All);
    assert!(filtered.len() < all.len());
}

#[test]
fn base_url_validation_rules() {
    // Plain https endpoints pass.
    validate_base_url("https://api.example.com/v1").expect("https url accepted");
    // Loopback http is allowed for local inference.
    validate_base_url("http://127.0.0.1:11434/v1").expect("loopback http accepted");
    validate_base_url("http://localhost:8080").expect("localhost http accepted");
    // Non-loopback http is rejected (SSRF / MITM hardening).
    assert!(validate_base_url("http://api.example.com/v1").is_err());
    // Credentials in URLs are rejected outright.
    assert!(validate_base_url("https://user:pass@api.example.com/v1").is_err());
    assert!(validate_base_url("https://user@api.example.com/v1").is_err());
    // Garbage is rejected.
    assert!(validate_base_url("not-a-url").is_err());
    assert!(validate_base_url("file:///etc/passwd").is_err());
}