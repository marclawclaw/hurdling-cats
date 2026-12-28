//! One Discord account, a bot's or a person's, as the adapter shows it, without Logos.

pub mod adapter;
mod api;
mod person;
mod saved;
mod secrets;
mod session;
mod translate;
mod wire;
mod world;

pub use adapter::{Adapter, Settings};

/// What to read again. Called from the adapter's own threads.
pub trait Events: Send + Sync + 'static {
    fn accounts_changed(&self);
    fn conversations_changed(&self, account: &str);
    fn changed(&self, account: &str, conversation: &str);
    fn settings_changed(&self);
}
