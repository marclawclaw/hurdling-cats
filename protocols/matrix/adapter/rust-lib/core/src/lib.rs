//! One Matrix account as the adapter shows it, without Logos.
#![recursion_limit = "256"]

pub mod adapter;
pub mod secrets;
pub mod session;
mod spaces;
pub mod translate;
pub mod verify;

pub use hurdling_cats_interface as interface;

/// What to read again. Called from the adapter's own threads.
pub trait Events: Send + Sync + 'static {
    fn accounts_changed(&self);
    fn conversations_changed(&self, account: &str);
    fn changed(&self, account: &str, conversation: &str);
    fn settings_changed(&self);
}
