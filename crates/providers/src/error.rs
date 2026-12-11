//! Structured provider errors. These are the errors shown to users; they are
//! always redacted and never leak secrets.

use thiserror::Error;

#[derive(Debug, Error, Clone)]
pub enum ProviderError {
    #[error("authentication failed for {provider}: {message}")]
    Auth { provider: String, message: String, hint: String },

    #[error("rate limited by {provider}: {message}")]
    RateLimit { provider: String, message: String, retry_after: Option<u64> },

    #[error("daily quota exhausted on {provider}: {message}")]
    QuotaExceeded { provider: String, message: String },

    #[error("model {model} not available on {provider}: {message}")]
    ModelNotFound { provider: String, model: String, message: String },

    #[error("{provider} requires your explicit consent before it can receive this data")]
    ConsentRequired { provider: String },

    #[error("network error talking to {provider}: {message}")]
    Network { provider: String, message: String },

    #[error("{provider} returned an unusable response: {message}")]
    Server { provider: String, message: String },

    #[error("{provider} sent a response this client cannot parse: {message}")]
    InvalidResponse { provider: String, message: String },

    #[error("request to {provider} was cancelled")]
    Cancelled { provider: String },

    #[error("request to {provider} exceeded its {seconds}s time budget")]
    Timeout { provider: String, seconds: u64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    Auth,
    RateLimit,
    QuotaExceeded,
    ModelNotFound,
    ConsentRequired,
    Network,
    Server,
    InvalidResponse,
    Cancelled,
    Timeout,
}

impl ProviderError {
    pub fn kind(&self) -> ErrorKind {
        match self {
            ProviderError::Auth { .. } => ErrorKind::Auth,
            ProviderError::RateLimit { .. } => ErrorKind::RateLimit,
            ProviderError::QuotaExceeded { .. } => ErrorKind::QuotaExceeded,
            ProviderError::ModelNotFound { .. } => ErrorKind::ModelNotFound,
            ProviderError::ConsentRequired { .. } => ErrorKind::ConsentRequired,
            ProviderError::Network { .. } => ErrorKind::Network,
            ProviderError::Server { .. } => ErrorKind::Server,
            ProviderError::InvalidResponse { .. } => ErrorKind::InvalidResponse,
            ProviderError::Cancelled { .. } => ErrorKind::Cancelled,
            ProviderError::Timeout { .. } => ErrorKind::Timeout,
        }
    }

    /// Should the app suggest the user wait/retry?
    pub fn retryable(&self) -> bool {
        matches!(self.kind(), ErrorKind::RateLimit | ErrorKind::Network | ErrorKind::Server | ErrorKind::Timeout)
    }

    /// A short, user-facing headline for UI badges.
    pub fn headline(&self) -> &'static str {
        match self.kind() {
            ErrorKind::Auth => "Authentication required",
            ErrorKind::RateLimit => "Rate limited",
            ErrorKind::QuotaExceeded => "Quota exceeded",
            ErrorKind::ModelNotFound => "Model unavailable",
            ErrorKind::ConsentRequired => "Consent required",
            ErrorKind::Network => "Network problem",
            ErrorKind::Server => "Provider error",
            ErrorKind::InvalidResponse => "Bad response",
            ErrorKind::Cancelled => "Cancelled",
            ErrorKind::Timeout => "Timed out",
        }
    }

    /// Map an HTTP status to an error kind for a given provider.
    pub fn from_status(provider: &str, status: reqwest::StatusCode, body: &str, retry_after: Option<u64>) -> Self {
        let redacted = free_llm_storage::redact::redact(&truncate(body, 500));
        match status.as_u16() {
            401 | 403 => ProviderError::Auth {
                provider: provider.to_string(),
                message: redacted,
                hint: "Check your API key in Provider Settings, or the provider's key help page.".to_string(),
            },
            402 => ProviderError::QuotaExceeded {
                provider: provider.to_string(),
                message: redacted,
            },
            404 => ProviderError::ModelNotFound {
                provider: provider.to_string(),
                model: "unknown".into(),
                message: redacted,
            },
            429 => ProviderError::RateLimit {
                provider: provider.to_string(),
                message: redacted,
                retry_after,
            },
            400..=499 => ProviderError::Server {
                provider: provider.to_string(),
                message: redacted,
            },
            _ => ProviderError::Server {
                provider: provider.to_string(),
                message: redacted,
            },
        }
    }
}

fn truncate(s: &str, max: usize) -> String {
    if s.len() <= max {
        s.to_string()
    } else {
        let mut end = max;
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        format!("{}…", &s[..end])
    }
}