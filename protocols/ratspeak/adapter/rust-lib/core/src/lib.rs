//! Ratspeak, a messenger on LXMF and Reticulum, as the adapter shows it, without Logos.
//!
//! Ratspeak's own program, the node, keeps the identity, the messages and the connections. `wire` talks to it over its
//! socket, `node` is what it says in our types, `servers` are those to choose from, `chats` is what we remember of it, and `adapter` keeps the two the same.

pub mod adapter;
mod chats;
mod node;
mod servers;
pub mod wire;

pub use hurdling_cats_interface as interface;

/// What to read again. Called from the adapter's own threads.
pub trait Events: Send + Sync + 'static {
    fn accounts_changed(&self);
    fn conversations_changed(&self, account: &str);
    fn changed(&self, account: &str, conversation: &str);
    fn settings_changed(&self);
}
