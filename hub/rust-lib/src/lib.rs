//! `hurdling_cats_module`: the hub behind Logos. What it does is in `core`.

mod ipc;

use hurdling_cats_hub::{bring_forward, Desktop, Event, Hub, Pace, SystemKeyring};
use hurdling_cats_interface::contract::{self, argument, Code, Error, Result};
use hurdling_cats_interface::hub::Place;
use logos_rust_sdk::{current_caller, LogosCaller};
use serde::Serialize;
use std::path::Path;
use std::sync::OnceLock;

/// The app calls as the first from its view or a `ui-host` backend, and as the second from a
/// `"backend": "module"`. `logosctl` calls as the host, which is neither. Module names are unsigned, so
/// this is only as good as what the person installs.
const UI: [&str; 2] = ["hurdling_cats_ui", "hurdling_cats_ui_backend"];

/// Only Hurdling Cats' own UI may call these. Every reply is JSON, `{"ok": value}` or
/// `{"error": {code, message}}`; the types are in interface/src/hub.rs.
pub trait HurdlingCatsModule: Send + Sync + 'static {
    fn adapters(&self) -> String;
    /// An adapter's `Info`, for the person to confirm. Connects nothing.
    fn inspect_adapter(&self, module: String) -> String;
    fn connect_adapter(&self, module: String) -> String;
    fn disconnect_adapter(&self, module: String) -> String;
    /// Pinned first, then newest first.
    fn conversations(&self) -> String;
    fn spaces(&self) -> String;
    fn threads(&self, place: String) -> String;
    fn members(&self, place: String) -> String;
    /// An empty `before` asks for the newest messages.
    fn window(&self, place: String, before: String, limit: i64) -> String;
    /// A message's picture, as a data URL. Waits for the network, for up to a minute. So do `save_file` and `play`.
    fn image(&self, place: String, key: String) -> String;
    /// The picture in this file, as `act` sends one.
    fn open_image(&self, path: String) -> String;
    /// This file, as `act` sends one. It has at most `most` bytes.
    fn open_file(&self, path: String, most: i64) -> String;
    /// Writes a message's picture or file into the folder, under this name or one like it that is free. Answers which.
    fn save_file(&self, place: String, key: String, folder: String, name: String) -> String;
    /// Starts to record a voice message for which `most` bytes are enough.
    fn record(&self, most: i64) -> String;
    /// Ends it. Answers with the file, as `act` sends one.
    fn recorded(&self, most: i64) -> String;
    fn discard_recording(&self) -> String;
    /// Plays a message's recording, in place of what plays.
    fn play(&self, place: String, key: String) -> String;
    /// The same for one that isn't sent yet, in base64.
    fn play_file(&self, file: String) -> String;
    fn stop_playing(&self) -> String;
    /// How far the recording and the playing are. A recording that nobody asks about for 4 seconds is given up.
    fn sound(&self) -> String;
    fn act(&self, place: String, action: String) -> String;
    /// This and the next six wait for the network, for up to a minute.
    fn open_chat(&self, module: String, account: String, address: String) -> String;
    fn create_group(&self, module: String, account: String, name: String) -> String;
    /// The addresses are a JSON list.
    fn invite(&self, place: String, addresses: String) -> String;
    fn invite_link(&self, place: String) -> String;
    fn accept_invite(&self, place: String) -> String;
    fn leave(&self, place: String) -> String;
    fn manage(&self, place: String, change: String) -> String;
    fn set_mark(&self, place: String, mark: String) -> String;
    fn set_space_mark(&self, module: String, account: String, space: String, mark: String) -> String;
    fn people(&self) -> String;
    fn name_person(&self, module: String, address: String, name: String) -> String;
    fn verify_person(&self, module: String, address: String, on: bool) -> String;
    fn ui_state(&self) -> String;
    fn set_ui_state(&self, state: String) -> String;
    fn kept(&self) -> String;
    fn set_kept(&self, text: String) -> String;
    /// Shows a notification of the desktop for a chat, in place of an earlier one for it.
    fn notify(&self, place: String, title: String, text: String) -> String;
    fn withdraw(&self, place: String) -> String;
    fn set_count(&self, count: i64) -> String;
    /// Takes all notifications away, and the number.
    fn clear_notifications(&self) -> String;
    fn on_context_ready(&self, _ctx: &RustModuleContext) {}
}

/// They say what to read again and carry no content: anyone can listen.
pub trait HurdlingCatsModuleEvents {
    fn adapters_changed(&self);
    fn conversations_changed(&self);
    /// The place is JSON, as in the calls.
    fn changed(&self, place: String);
    /// The person clicked the notification for this chat.
    fn notification_clicked(&self, place: String);
}

include!(concat!(env!("CARGO_MANIFEST_DIR"), "/generated/provider_gen.rs"));

#[derive(Default)]
struct Module(OnceLock<Hub>, OnceLock<Desktop>);

fn emit(event: Event) {
    match event {
        Event::AdaptersChanged => emit_adapters_changed(),
        Event::ConversationsChanged => emit_conversations_changed(),
        Event::Changed(place) => emit_changed(&serde_json::json!(place).to_string()),
    }
}

impl Module {
    fn answer<T: Serialize>(&self, f: impl FnOnce(&Hub) -> Result<T>) -> String {
        let allowed = matches!(current_caller(), LogosCaller::Module { name, .. } if UI.contains(&name.as_str()));
        contract::write(match self.0.get() {
            _ if !allowed => Err(Error::new(Code::NotAllowed, "only Hurdling Cats may ask this")),
            Some(hub) => f(hub),
            None => Err(Error::new(Code::Unavailable, "the hub has nowhere to keep its settings")),
        })
    }
}

fn no_desktop() -> Error {
    Error::new(Code::Unavailable, "the hub is still starting")
}

fn place(json: &str) -> Result<Place> {
    argument(json)
}

/// A size, as the calls have it.
fn bytes(n: i64) -> usize {
    usize::try_from(n).unwrap_or(0)
}

impl HurdlingCatsModule for Module {
    fn on_context_ready(&self, ctx: &RustModuleContext) {
        if !ctx.instance_persistence_path.is_empty() {
            let dir = Path::new(&ctx.instance_persistence_path);
            let inside = dir.to_owned();
            self.1.get_or_init(|| {
                Desktop::new(Box::new(move |place| {
                    emit_notification_clicked(&serde_json::json!(place).to_string());
                    bring_forward(&inside);
                }))
            });
            self.0.get_or_init(|| Hub::start(dir, Box::new(ipc::Modules), Box::new(SystemKeyring), Pace::default(), Box::new(emit)));
        }
    }

    fn adapters(&self) -> String {
        self.answer(|h| Ok(h.adapters()))
    }

    fn inspect_adapter(&self, module: String) -> String {
        self.answer(|h| h.inspect_adapter(&module))
    }

    fn connect_adapter(&self, module: String) -> String {
        self.answer(|h| h.connect_adapter(&module))
    }

    fn disconnect_adapter(&self, module: String) -> String {
        self.answer(|h| h.disconnect_adapter(&module))
    }

    fn conversations(&self) -> String {
        self.answer(|h| Ok(h.conversations()))
    }

    fn spaces(&self) -> String {
        self.answer(|h| Ok(h.spaces()))
    }

    fn threads(&self, at: String) -> String {
        self.answer(|h| h.threads(&place(&at)?))
    }

    fn members(&self, at: String) -> String {
        self.answer(|h| h.members(&place(&at)?))
    }

    fn window(&self, at: String, before: String, limit: i64) -> String {
        let before = Some(before.as_str()).filter(|b| !b.is_empty());
        self.answer(|h| h.window(&place(&at)?, before, limit))
    }

    fn image(&self, at: String, key: String) -> String {
        self.answer(|h| h.image(&place(&at)?, &key))
    }

    fn open_image(&self, path: String) -> String {
        self.answer(|h| h.open_image(&path))
    }

    fn open_file(&self, path: String, most: i64) -> String {
        self.answer(|h| h.open_file(&path, bytes(most) as u64))
    }

    fn save_file(&self, at: String, key: String, folder: String, name: String) -> String {
        self.answer(|h| h.save_file(&place(&at)?, &key, &folder, &name))
    }

    fn record(&self, most: i64) -> String {
        self.answer(|h| h.record(bytes(most)))
    }

    fn recorded(&self, most: i64) -> String {
        self.answer(|h| h.recorded(bytes(most)))
    }

    fn discard_recording(&self) -> String {
        self.answer(|h| Ok(h.discard_recording()))
    }

    fn play(&self, at: String, key: String) -> String {
        self.answer(|h| h.play(&place(&at)?, &key))
    }

    fn play_file(&self, file: String) -> String {
        self.answer(|h| h.play_file(&file))
    }

    fn stop_playing(&self) -> String {
        self.answer(|h| Ok(h.stop_playing()))
    }

    fn sound(&self) -> String {
        self.answer(|h| Ok(h.sound()))
    }

    fn act(&self, at: String, action: String) -> String {
        self.answer(|h| h.act(&place(&at)?, argument(&action)?))
    }

    fn open_chat(&self, module: String, account: String, address: String) -> String {
        self.answer(|h| h.open_chat(&module, &account, &address))
    }

    fn create_group(&self, module: String, account: String, name: String) -> String {
        self.answer(|h| h.create_group(&module, &account, &name))
    }

    fn invite(&self, at: String, addresses: String) -> String {
        self.answer(|h| h.invite(&place(&at)?, &argument::<Vec<String>>(&addresses)?))
    }

    fn invite_link(&self, at: String) -> String {
        self.answer(|h| h.invite_link(&place(&at)?))
    }

    fn accept_invite(&self, at: String) -> String {
        self.answer(|h| h.accept_invite(&place(&at)?))
    }

    fn leave(&self, at: String) -> String {
        self.answer(|h| h.leave(&place(&at)?))
    }

    fn manage(&self, at: String, change: String) -> String {
        self.answer(|h| h.manage(&place(&at)?, argument(&change)?))
    }

    fn set_mark(&self, at: String, mark: String) -> String {
        self.answer(|h| h.set_mark(&place(&at)?, argument(&mark)?))
    }

    fn set_space_mark(&self, module: String, account: String, space: String, mark: String) -> String {
        self.answer(|h| h.set_space_mark(&module, &account, &space, argument(&mark)?))
    }

    fn people(&self) -> String {
        self.answer(|h| Ok(h.people()))
    }

    fn name_person(&self, module: String, address: String, name: String) -> String {
        self.answer(|h| h.name_person(&module, &address, &name))
    }

    fn verify_person(&self, module: String, address: String, on: bool) -> String {
        self.answer(|h| h.verify_person(&module, &address, on))
    }

    fn ui_state(&self) -> String {
        self.answer(|h| Ok(h.ui_state()))
    }

    fn set_ui_state(&self, state: String) -> String {
        self.answer(|h| h.set_ui_state(state))
    }

    fn kept(&self) -> String {
        self.answer(|h| h.kept())
    }

    fn set_kept(&self, text: String) -> String {
        self.answer(|h| h.set_kept(text))
    }

    fn notify(&self, at: String, title: String, text: String) -> String {
        self.answer(|_| self.1.get().ok_or_else(no_desktop)?.notify(&place(&at)?, &title, &text))
    }

    fn withdraw(&self, at: String) -> String {
        self.answer(|_| self.1.get().ok_or_else(no_desktop)?.withdraw(&place(&at)?))
    }

    fn set_count(&self, count: i64) -> String {
        self.answer(|_| self.1.get().ok_or_else(no_desktop)?.set_count(count.clamp(0, u32::MAX.into()) as u32))
    }

    fn clear_notifications(&self) -> String {
        self.answer(|_| self.1.get().ok_or_else(no_desktop)?.clear())
    }
}

#[no_mangle]
pub extern "Rust" fn logos_module_install() {
    install::<Module>();
}
