//! Matrix as a Logos module: `chat_provider` for the hub, and `settings.lidl` for the settings app.
#![recursion_limit = "256"]

use hurdling_cats_interface::contract::{self, argument, Code, Error, Provider, Result};
use hurdling_cats_matrix::{adapter::Adapter, Events};
use logos_rust_sdk::{current_caller, LogosCaller};
use serde::Serialize;
use std::{path::Path, sync::{Arc, OnceLock}};

include!(concat!(env!("CARGO_MANIFEST_DIR"), "/generated/provider_gen.rs"));

/// Module names are unsigned, so these are only as good as what the person installs. The app calls as
/// the first from its view; a test's stand-in for it as the second.
const HUB: &[&str] = &["hurdling_cats_module"];
const SETTINGS: &[&str] = &["hurdling_cats_matrix_ui", "hurdling_cats_matrix_ui_backend"];

struct Emit;

impl Events for Emit {
    fn accounts_changed(&self) {
        emit_accounts_changed();
    }

    fn conversations_changed(&self, account: &str) {
        emit_conversations_changed(account);
    }

    fn changed(&self, account: &str, conversation: &str) {
        emit_changed(account, conversation);
    }

    fn settings_changed(&self) {
        emit_settings_changed();
    }
}

#[derive(Default)]
struct Matrix(OnceLock<std::result::Result<Adapter, String>>);

impl Matrix {
    fn answer<T: Serialize>(&self, callers: &[&str], f: impl FnOnce(&Adapter) -> Result<T>) -> String {
        let allowed = matches!(current_caller(), LogosCaller::Module { name, .. } if callers.contains(&name.as_str()));
        contract::write(match self.0.get() {
            _ if !allowed => Err(Error::new(Code::NotAllowed, format!("only {} may ask this", callers[0]))),
            Some(Ok(adapter)) => f(adapter),
            Some(Err(why)) => Err(Error::new(Code::Unavailable, why.as_str())),
            None => Err(Error::new(Code::Unavailable, "the adapter is still starting")),
        })
    }
}

impl HurdlingCatsMatrixModule for Matrix {
    fn on_context_ready(&self, ctx: &RustModuleContext) {
        let _ = self.0.set(Adapter::open(Path::new(&ctx.instance_persistence_path), Arc::new(Emit)));
    }

    fn provider_info(&self) -> String {
        self.answer(HUB, |a| a.info())
    }

    fn accounts(&self) -> String {
        self.answer(HUB, |a| a.accounts())
    }

    fn conversations(&self, account: String) -> String {
        self.answer(HUB, |a| {
            a.hub_reads();
            a.conversations(&account)
        })
    }

    fn spaces(&self, account: String) -> String {
        self.answer(HUB, |a| a.spaces(&account))
    }

    fn threads(&self, account: String, conversation: String) -> String {
        self.answer(HUB, |a| a.threads(&account, &conversation))
    }

    fn members(&self, account: String, conversation: String) -> String {
        self.answer(HUB, |a| a.members(&account, &conversation))
    }

    fn window(&self, account: String, conversation: String, before: String, limit: i64) -> String {
        let before = Some(before.as_str()).filter(|b| !b.is_empty());
        let limit = u32::try_from(limit.max(0)).unwrap_or(u32::MAX);
        self.answer(HUB, |a| a.window(&account, &conversation, before, limit))
    }

    fn image(&self, account: String, conversation: String, key: String) -> String {
        self.answer(HUB, |a| a.image(&account, &conversation, &key))
    }

    fn act(&self, account: String, conversation: String, action_json: String) -> String {
        self.answer(HUB, |a| a.act(&account, &conversation, argument(&action_json)?))
    }

    fn open_chat(&self, account: String, address: String) -> String {
        self.answer(HUB, |a| a.open_chat(&account, &address))
    }

    fn create_group(&self, account: String, name: String) -> String {
        self.answer(HUB, |a| a.create_group(&account, &name))
    }

    fn invite(&self, account: String, conversation: String, addresses_json: String) -> String {
        self.answer(HUB, |a| a.invite(&account, &conversation, &argument::<Vec<String>>(&addresses_json)?))
    }

    fn invite_link(&self, account: String, conversation: String) -> String {
        self.answer(HUB, |a| a.invite_link(&account, &conversation))
    }

    fn accept_invite(&self, account: String, conversation: String) -> String {
        self.answer(HUB, |a| a.accept_invite(&account, &conversation))
    }

    fn leave(&self, account: String, conversation: String) -> String {
        self.answer(HUB, |a| a.leave(&account, &conversation))
    }

    fn manage(&self, account: String, conversation: String, change_json: String) -> String {
        self.answer(HUB, |a| a.manage(&account, &conversation, argument(&change_json)?))
    }

    fn settings(&self) -> String {
        self.answer(SETTINGS, |a| Ok(a.settings()))
    }

    fn discover(&self, address: String) -> String {
        self.answer(SETTINGS, |a| a.discover(&address))
    }

    fn login_password(&self, user: String, password: String) -> String {
        self.answer(SETTINGS, |a| a.login_password(user, password))
    }

    fn login_oauth(&self) -> String {
        self.answer(SETTINGS, |a| a.login_oauth())
    }

    fn cancel_login(&self) -> String {
        self.answer(SETTINGS, |a| {
            a.cancel_login();
            Ok(())
        })
    }

    fn recover(&self, recovery_key: String) -> String {
        self.answer(SETTINGS, |a| a.recover(recovery_key))
    }

    fn verify(&self) -> String {
        self.answer(SETTINGS, |a| a.verify())
    }

    fn verify_match(&self, same: bool) -> String {
        self.answer(SETTINGS, |a| a.verify_match(same))
    }

    fn verify_cancel(&self) -> String {
        self.answer(SETTINGS, |a| a.verify_cancel())
    }

    fn set_receipts(&self, on: bool) -> String {
        self.answer(SETTINGS, |a| a.set_receipts(on))
    }

    fn log_out(&self, force: bool) -> String {
        self.answer(SETTINGS, |a| a.log_out(force))
    }

    fn retry(&self) -> String {
        self.answer(SETTINGS, |a| a.retry())
    }
}

#[no_mangle]
pub extern "Rust" fn logos_module_install() {
    // The daemon keeps what a module prints, and a panic's message may quote what was being handled.
    std::panic::set_hook(Box::new(|p| eprintln!("panic at {}", p.location().map(ToString::to_string).unwrap_or_default())));
    install::<Matrix>();
}
