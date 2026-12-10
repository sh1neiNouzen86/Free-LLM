//! Shared application logic for Free-LLM.
//!
//! `Core` owns the catalog, the credential store, settings, and chat
//! orchestration. The desktop app and the IPC server both drive it through
//! this crate so the CLI can never end up with its own copy of business logic.

pub mod chat;
pub mod core;
pub mod socket;

pub use chat::start_chat;
pub use core::Core;
