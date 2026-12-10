//! Live catalog refresh.
//!
//! Fetches the official free-llm-data catalog over https with strict limits:
//! fixed allowlisted URLs, 10 MiB cap, 20s timeout, and the same validation as
//! the embedded snapshot. Never follows unbounded redirects (default 10 max)
//! and never executes anything from the response.

use crate::source::{LIVE_CATALOG_FALLBACK_URL, LIVE_CATALOG_URL, MAX_CATALOG_BYTES};
use crate::types::Catalog;

pub async fn fetch_live_catalog() -> anyhow::Result<Catalog> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .redirect(reqwest::redirect::Policy::limited(5))
        .user_agent(concat!("Free-LLM/", env!("CARGO_PKG_VERSION")))
        .build()?;

    let mut last_err = None;
    for url in [LIVE_CATALOG_URL, LIVE_CATALOG_FALLBACK_URL] {
        match fetch_one(&client, url).await {
            Ok(catalog) => return Ok(catalog),
            Err(e) => {
                log::warn!("catalog fetch from {url} failed: {e:#}");
                last_err = Some((url, e));
            }
        }
    }
    let (url, e) = last_err.unwrap_or_else(|| panic!("at least one URL tried"));
    Err(anyhow::anyhow!("could not fetch catalog from {url}: {e:#}"))
}

async fn fetch_one(client: &reqwest::Client, url: &str) -> anyhow::Result<Catalog> {
    let resp = client.get(url).send().await?;
    let status = resp.status();
    if !status.is_success() {
        anyhow::bail!("HTTP {status} from {url}");
    }
    let bytes = resp
        .bytes()
        .await?
        .bytes();
    if bytes.len() > MAX_CATALOG_BYTES {
        anyhow::bail!("catalog payload exceeds {MAX_CATALOG_BYTES} bytes");
    }
    Ok(Catalog::from_json(bytes.to_vec())?)
}