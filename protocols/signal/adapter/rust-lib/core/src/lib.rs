//! One Signal account, linked to a phone's, as the adapter shows it, without Logos.
//!
//! Built on presage and libsignal, so under the AGPL-3.0, unlike the rest of the repository.
#![recursion_limit = "256"]

pub mod adapter;
pub mod chats;
pub mod history;
pub mod network;
pub mod secrets;
pub mod session;
pub mod translate;

pub use hurdling_cats_interface as interface;

/// What to read again. Called from the adapter's own threads.
pub trait Events: Send + Sync + 'static {
    fn accounts_changed(&self);
    fn conversations_changed(&self, account: &str);
    fn changed(&self, account: &str, conversation: &str);
    fn settings_changed(&self);
}
