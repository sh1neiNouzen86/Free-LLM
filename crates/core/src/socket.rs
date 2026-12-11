//! Local IPC socket path + access rules.
//!
//! The socket lives in the per-user runtime directory (mode 0700) so only the
//! owning user can reach it; we fall back to the state directory otherwise.
//! Never placed in a world-writable location.

use std::path::PathBuf;

use anyhow::{Context, Result};

/// Default socket filename.
pub const SOCKET_NAME: &str = "free-llm-ipc.sock";

/// Where this host should bind (or connect to).
pub fn socket_path() -> Result<PathBuf> {
    if let Ok(runtime) = std::env::var("XDG_RUNTIME_DIR") {
        let dir = PathBuf::from(runtime);
        if dir.is_dir() {
            return Ok(dir.join(SOCKET_NAME));
        }
    }
    let dir = free_llm_storage::ensure_state_dir()?;
    Ok(dir.join(SOCKET_NAME))
}

/// Remove a stale socket file, if any, so a fresh bind can succeed.
///
/// A socket is considered stale when nothing answers a connect attempt on it.
pub async fn remove_if_stale(path: &std::path::Path) {
    if !path.exists() {
        return;
    }
    if tokio::net::UnixStream::connect(path).await.is_ok() {
        // Something is genuinely serving here; leave it alone.
        return;
    }
    let _ = std::fs::remove_file(path);
    log::debug!("removed stale IPC socket at {}", path.display());
}

/// Set owner-only permissions on the socket file (best effort).
pub fn restrict_permissions(path: &std::path::Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    let _ = path;
    #[cfg(not(unix))]
    {
        log::debug!("no permission tightening needed on {}", path.display());
    }
}

/// Ensure the socket path's parent directory exists and is private.
pub fn ensure_parent_dir(path: &std::path::Path) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
        }
    }
    Ok(())
}