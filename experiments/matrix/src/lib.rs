//! Builds the Matrix adapter's code outside a Logos module, so it can be tested with plain cargo.
#![recursion_limit = "256"]

#[path = "../../../protocols/matrix/adapter/rust-lib/src/session.rs"]
pub mod session;
#[path = "../../../protocols/matrix/adapter/rust-lib/src/translate.rs"]
pub mod translate;
