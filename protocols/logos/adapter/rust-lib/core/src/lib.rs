//! Logos Chat as a `chat_provider`, over a [`chat::Chat`].
//!
//! One worker thread reads chat_module into memory and hands it our messages; the contract's calls
//! answer from that memory. Only `open_chat`, `create_group`, `invite` and `leave` wait for chat_module
//! themselves.

mod adapter;
mod changes;
pub mod chat;
pub mod community;
mod errors;
mod joining;
mod pieces;
mod saved;

pub use adapter::{Adapter, Events, Hiding, Identity, Joined, Networks, Settings, Waits, PRESETS};
pub use errors::plain;
