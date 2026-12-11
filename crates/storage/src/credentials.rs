//! Credential storage.
//!
//! Priority:
//! 1. OS secret store (Secret Service on Linux, Keychain on macOS, DPAPI on
//!    Windows) via the `keyring` crate.
//! 2. If no OS store is available, a `0600` file in the state dir — and the
//!    app surfaces a clear warning instead of silently storing plaintext.
//!
//! Keys are always scoped by provider slug, so a key can never leak to a
//! different provider's endpoint.

use std::collections::HashMap;

use anyhow::Result;

const SERVICE: &str = "free-llm";

/// Credential store backed by the OS when possible.
pub struct CredentialStore {
    backend: Backend,
}

enum Backend {
    Os,
    FileFallback,
}

impl CredentialStore {
    pub fn open() -> Self {
        let backend = match probe_os_store() {
            Ok(()) => Backend::Os,
            Err(_) => Backend::FileFallback,
        };
        Self { backend }
    }

    pub fn using_os_store(&self) -> bool {
        matches!(self.backend, Backend::Os)
    }

    pub fn set_key(&self, provider_slug: &str, key: &str) -> Result<()> {
        match &self.backend {
            Backend::Os => {
                let entry = keyring::Entry::new(SERVICE, provider_slug)?;
                entry.set_password(key)?;
            }
            Backend::FileFallback => {
                let mut map = load_file()?;
                map.insert(provider_slug.to_string(), key.to_string());
                save_file(&map)?;
                log::warn!("no OS credential store available; key for {provider_slug} stored in a 0600 file");
            }
        }
        Ok(())
    }

    pub fn get_key(&self, provider_slug: &str) -> Result<Option<String>> {
        match &self.backend {
            Backend::Os => {
                let entry = keyring::Entry::new(SERVICE, provider_slug)?;
                match entry.get_password() {
                    Ok(k) => Ok(Some(k)),
                    Err(keyring::Error::NoEntry) => Ok(None),
                    Err(e) => Err(e.into()),
                }
            }
            Backend::FileFallback => Ok(load_file()?.remove(provider_slug)),
        }
    }

    pub fn delete_key(&self, provider_slug: &str) -> Result<()> {
        match &self.backend {
            Backend::Os => {
                let entry = keyring::Entry::new(SERVICE, provider_slug)?;
                match entry.delete_credential() {
                    Ok(()) => Ok(()),
                    Err(keyring::Error::NoEntry) => Ok(()),
                    Err(e) => Err(e.into()),
                }
            }
            Backend::FileFallback => {
                let mut map = load_file()?;
                map.remove(provider_slug);
                save_file(&map)?;
                Ok(())
            }
        }
    }

    /// All provider slugs that have a stored key.
    pub fn list_slugs(&self) -> Result<Vec<String>> {
        match &self.backend {
            Backend::Os => {
                // Secret Service has no portable enumeration API; the app
                // tracks which slugs it stored keys for in settings-adjacent
                // metadata instead. Return empty here.
                Ok(Vec::new())
            }
            Backend::FileFallback => Ok(load_file()?.keys().cloned().collect()),
        }
    }
}

fn probe_os_store() -> Result<()> {
    // The workspace pins keyring with `sync-secret-service` enabled, so the
    // secret-service backend is always compiled in; probing it here is safe.
    let _ = keyring::Entry::new(SERVICE, "__probe__")?;
    Ok(())
}

fn file_path() -> Result<std::path::PathBuf> {
    Ok(crate::ensure_state_dir()?.join("credentials.json"))
}

fn load_file() -> Result<HashMap<String, String>> {
    let path = file_path()?;
    if !path.exists() {
        return Ok(HashMap::new());
    }
    let bytes = std::fs::read(&path)?;
    Ok(serde_json::from_slice(&bytes)?)
}

fn save_file(map: &HashMap<String, String>) -> Result<()> {
    let path = file_path()?;
    let json = serde_json::to_string_pretty(map)?;
    crate::config::write_private(&path, json.as_bytes())
}