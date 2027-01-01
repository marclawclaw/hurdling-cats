//! Logos Chat as a Logos module: `chat_provider` for the hub, and `settings.lidl` for the settings app.

mod upstream;

use hurdling_cats_interface::contract::{self, argument, Code, Error, Provider, Result};
use hurdling_cats_logos::{Adapter, Events};
use logos_rust_sdk::{current_caller, LogosCaller};
use serde::Serialize;
use std::{path::Path, sync::{Arc, OnceLock}};

include!(concat!(env!("CARGO_MANIFEST_DIR"), "/generated/provider_gen.rs"));

/// Module names are unsigned, so these are only as good as what the person installs. The app calls as
/// the first from its view; a test's stand-in for it as the second.
const HUB: &[&str] = &["hurdling_cats_module"];
const SETTINGS: &[&str] = &["hurdling_cats_logos_ui", "hurdling_cats_logos_ui_backend"];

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
struct Logos(Arc<OnceLock<Adapter>>);

impl Logos {
    fn answer<T: Serialize>(&self, callers: &[&str], f: impl FnOnce(&Adapter) -> Result<T>) -> String {
        let allowed = matches!(current_caller(), LogosCaller::Module { name, .. } if callers.contains(&name.as_str()));
        contract::write(match self.0.get() {
            _ if !allowed => Err(Error::new(Code::NotAllowed, format!("only {} may ask this", callers[0]))),
            Some(adapter) => f(adapter),
            None => Err(Error::new(Code::Unavailable, "the adapter is still starting")),
        })
    }
}

impl HurdlingCatsLogosModule for Logos {
    fn on_context_ready(&self, ctx: &RustModuleContext) {
        let cell = self.0.clone();
        let dir = ctx.instance_persistence_path.clone();
        std::thread::spawn(move || {
            // Before the adapter starts chat_module, so nothing it says first is missed.
            upstream::follow(Arc::downgrade(&cell));
            let _ = cell.set(Adapter::open(Path::new(&dir), Arc::new(upstream::Module), Arc::new(Emit), Default::default()));
        });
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

    fn start(&self, preset: String) -> String {
        self.answer(SETTINGS, |a| a.start(&preset))
    }

    fn read_invitation(&self, text: String) -> String {
        self.answer(SETTINGS, |a| a.read_invitation(&text))
    }

    fn open_invitation(&self, path: String) -> String {
        self.answer(SETTINGS, |a| a.open_invitation(&path))
    }

    fn join(&self, text: String) -> String {
        self.answer(SETTINGS, |a| a.join(&text))
    }

    fn use_network(&self, id: String) -> String {
        self.answer(SETTINGS, |a| a.use_network(&id))
    }

    fn invitation(&self) -> String {
        self.answer(SETTINGS, |a| a.invitation())
    }

    fn set_name(&self, account: String, name: String) -> String {
        self.answer(SETTINGS, |a| a.set_name(&account, &name))
    }

    fn new_identity(&self, name: String, throwaway: bool) -> String {
        self.answer(SETTINGS, |a| a.new_identity(&name, throwaway))
    }

    fn remove_identity(&self, address: String) -> String {
        self.answer(SETTINGS, |a| a.remove_identity(&address))
    }

    fn remove_device(&self, account: String, device: String) -> String {
        self.answer(SETTINGS, |a| a.remove_device(&account, &device))
    }

    fn rejoin(&self, account: String) -> String {
        self.answer(SETTINGS, |a| a.rejoin(&account))
    }

    fn save_backup(&self, account: String, path: String, passphrase: String) -> String {
        self.answer(SETTINGS, |a| a.save_backup(&account, &path, &passphrase))
    }

    fn restore_backup(&self, path: String, passphrase: String) -> String {
        self.answer(SETTINGS, |a| a.restore_backup(&path, &passphrase))
    }

    fn hide(&self, on: bool) -> String {
        self.answer(SETTINGS, |a| a.hide(on))
    }

    fn delete_ended(&self) -> String {
        self.answer(SETTINGS, |a| a.delete_ended())
    }
}

#[no_mangle]
pub extern "Rust" fn logos_module_install() {
    // The daemon keeps what a module prints, and a panic's message may quote what was being handled.
    std::panic::set_hook(Box::new(|p| eprintln!("panic at {}", p.location().map(ToString::to_string).unwrap_or_default())));
    install::<Logos>();
}
