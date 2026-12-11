//! Settings persistence. Settings never contain secrets — API keys live in
//! the OS credential store (see [`crate::credentials`]).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Currently selected provider slug.
    pub active_provider: Option<String>,
    /// Currently selected model id within the active provider.
    pub active_model: Option<String>,
    /// Custom base URL override for the active provider (validated on save).
    pub base_url_override: Option<String>,
    /// Ask before sending conversation content to a provider for the first
    /// time in a session? (consent gate; stored so users can turn it off)
    pub consent_prompt: bool,
    /// Temperature override; None = provider default.
    pub temperature: Option<f32>,
    /// Max output tokens override.
    pub max_tokens: Option<u32>,
    /// Theme name.
    pub theme: String,
    /// Schema version for forward migration.
    pub schema_version: u32,
}

pub const CURRENT_SCHEMA: u32 = 1;

impl Settings {
    pub fn path() -> anyhow::Result<PathBuf> {
        let dir = crate::ensure_state_dir()?;
        Ok(dir.join("config.json"))
    }

    pub fn load() -> anyhow::Result<Self> {
        let path = Self::path()?;
        if !path.exists() {
            return Ok(Self::default_with_schema());
        }
        let bytes = std::fs::read(&path)?;
        let mut s: Settings = serde_json::from_slice(&bytes)?;
        if s.schema_version > CURRENT_SCHEMA {
            log::warn!("config schema {} is newer than supported {CURRENT_SCHEMA}", s.schema_version);
        }
        s.schema_version = CURRENT_SCHEMA;
        Ok(s)
    }

    fn default_with_schema() -> Self {
        Self {
            schema_version: CURRENT_SCHEMA,
            ..Default::default()
        }
    }

    pub fn save(&self) -> anyhow::Result<()> {
        let path = Self::path()?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self)?;
        write_private(&path, json.as_bytes())?;
        Ok(())
    }
}

/// Write a file with owner-only permissions (atomic replace).
pub(crate) fn write_private(path: &std::path::Path, bytes: &[u8]) -> anyhow::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
    }
    std::fs::rename(&tmp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_roundtrip() {
        let s = Settings {
            active_provider: Some("groq-cloud".into()),
            active_model: Some("llama-3.3-70b".into()),
            theme: "dark".into(),
            schema_version: CURRENT_SCHEMA,
            ..Default::default()
        };
        let json = serde_json::to_string(&s).unwrap();
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(back.active_provider, Some("groq-cloud".into()));
        assert_eq!(back.theme, "dark");
    }
}