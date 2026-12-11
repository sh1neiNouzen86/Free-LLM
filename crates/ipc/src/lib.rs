//! Typed, versioned local IPC for Free-LLM.
//!
//! The desktop app and the CLI both drive [`free_llm_core::Core`] through
//! this protocol so business logic lives in exactly one place. Transport is
//! NDJSON over a Unix domain socket in the per-user runtime directory
//! (mode 0600), never a world-writable path.
//!
//! - [`protocol`]: wire types (requests, responses, stream events, errors).
//! - [`server`]: bind the socket and serve requests from [`Core`].
//! - [`client`]: connect and issue typed requests, including streamed chats.

pub mod client;
pub mod protocol;
pub mod server;

pub use client::Client;
pub use protocol::{Message, PROTOCOL_VERSION};