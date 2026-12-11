//! Persistence for Free-LLM.
//!
//! Layout (XDG):
//! - `$XDG_CONFIG_HOME/free-llm/config.json`        — settings (never contains secrets)
//! - `$XDG_STATE_HOME/free-llm/conversations/`      — one JSON file per conversation
//! - OS credential store (Secret Service / Keychain / DPAPI) for API keys;
//!   if unavailable, keys stay in a `0600` file and the app says so plainly.
//!
//! Security invariants:
//! - secrets are never written into config.json or logs
//! - every log/diagnostic string passes through [`redact`]
//! - local state files are created with owner-only permissions

pub mod config;
pub mod conversations;
pub mod credentials;
pub mod redact;

use anyhow::Result;

pub use config::Settings;
pub use credentials::CredentialStore;

/// Base directory for user data (config, conversations, keys).
pub fn state_dir() -> Result<std::path::PathBuf> {
    let dir = dirs::state_dir()
        .or_else(|| dirs::data_local_dir())
        .ok_or_else(|| anyhow::anyhow!("could not determine state directory"))?
        .join("free-llm");
    Ok(dir)
}

/// Create the state dir tree with owner-only permissions.
pub fn ensure_state_dir() -> Result<std::path::PathBuf> {
    let dir = state_dir()?;
    std::fs::create_dir_all(&dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(dir)
}