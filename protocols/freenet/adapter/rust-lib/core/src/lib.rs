//! River, freenet.org's chat, as the adapter shows it, without Logos.
//!
//! A River room is a contract that a Freenet node holds: one state that anybody may merge changes into, which its
//! code lets through or drops. `room` is that state and what we may do to it, `store` keeps it and all messages seen,
//! `node` is the connection, and `session` keeps the two sides the same.

pub mod adapter;
pub mod node;
pub mod room;
pub mod secrets;
mod session;
mod store;

pub use hurdling_cats_interface as interface;

/// What to read again. Called from the adapter's own threads.
pub trait Events: Send + Sync + 'static {
    fn accounts_changed(&self);
    fn conversations_changed(&self, account: &str);
    fn changed(&self, account: &str, conversation: &str);
    fn settings_changed(&self);
}
