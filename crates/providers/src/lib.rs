//! Provider adapters.
//!
//! Every adapter talks to an official provider API endpoint. Adapters:
//! - validate and redact everything they log,
//! - enforce timeouts and response size caps,
//! - map provider failures onto structured [`ProviderError`]s that explain
//!   rate limits, quotas, auth problems, and consent issues to the user,
//! - never bypass auth, rate limits, or access controls: a 429 is reported,
//!   never retried in a way that hammers the provider.

pub mod error;
pub mod request;
pub mod openai_compat;
pub mod anthropic;
pub mod ollama;
pub mod factory;

pub use error::{ProviderError, ErrorKind};
pub use request::{ChatMessage, ChatRequest, ChatEvent, Usage};