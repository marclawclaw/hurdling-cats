//! Matrix as a Logos module. A spike (S1): the methods answer in plain text, until the shared
//! contract exists, and nobody's identity is checked. Not for use with a real account.
#![recursion_limit = "256"]

mod session;
mod translate;

use hurdling_cats_interface::text_ui;
use session::Session;
use std::{path::PathBuf, sync::Arc};

pub trait HurdlingCatsMatrixModule: Send + 'static {
    fn login(&mut self, homeserver: String, user: String, password: String) -> String;
    /// Our Matrix id and how sync is doing, or "logged out".
    fn status(&mut self) -> String;
    /// One line per conversation: id, "invited" or "joined", "encrypted" or "plain", name.
    fn conversations(&mut self) -> String;
    fn open_chat(&mut self, user: String) -> String;
    fn accept_invite(&mut self, conversation: String) -> String;
    /// The conversation as the plain-text UI shows it.
    fn show(&mut self, conversation: String) -> String;
    fn send(&mut self, conversation: String, text: String) -> String;
    /// How many changes were announced since the module started.
    fn changes(&mut self) -> i64;
    fn on_context_ready(&mut self, _ctx: &RustModuleContext) {}
}

pub trait HurdlingCatsMatrixModuleEvents {
    /// Something in this conversation is new; read it again.
    fn changed(&self, conversation: String);
}

include!(concat!(env!("CARGO_MANIFEST_DIR"), "/generated/provider_gen.rs"));

static CHANGES: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

#[derive(Default)]
struct Matrix {
    dir: PathBuf,
    session: Option<Session>,
    failed: Option<String>,
}

fn announce() -> Arc<dyn Fn(&str) + Send + Sync> {
    Arc::new(|conversation| {
        CHANGES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        emit_changed(conversation);
    })
}

impl Matrix {
    fn with(&mut self, f: impl FnOnce(&mut Session) -> Result<String, String>) -> String {
        match &mut self.session {
            Some(s) => f(s).unwrap_or_else(|e| format!("error: {e}")),
            None => "error: logged out".into(),
        }
    }
}

impl HurdlingCatsMatrixModule for Matrix {
    fn on_context_ready(&mut self, ctx: &RustModuleContext) {
        self.dir = PathBuf::from(&ctx.instance_persistence_path);
        match Session::restore(&self.dir, announce()) {
            Ok(session) => self.session = session,
            Err(e) => self.failed = Some(e),
        }
    }

    fn login(&mut self, homeserver: String, user: String, password: String) -> String {
        if self.session.is_some() {
            return "error: already logged in".into();
        }
        match Session::login(&self.dir, &homeserver, &user, &password, announce()) {
            Ok(s) => {
                let status = s.status();
                self.session = Some(s);
                status
            }
            Err(e) => format!("error: {e}"),
        }
    }

    fn status(&mut self) -> String {
        match (&self.session, &self.failed) {
            (Some(s), _) => s.status(),
            (None, Some(e)) => format!("error: {e}"),
            (None, None) => "logged out".into(),
        }
    }

    fn conversations(&mut self) -> String {
        self.with(|s| Ok(s.conversations().iter().map(|c| format!("{} {} {} {}\n", c.id,
            if c.invited { "invited" } else { "joined" },
            if c.encrypted { "encrypted" } else { "plain" }, c.name)).collect()))
    }

    fn open_chat(&mut self, user: String) -> String {
        self.with(|s| s.open_chat(&user))
    }

    fn accept_invite(&mut self, conversation: String) -> String {
        self.with(|s| s.accept_invite(&conversation).map(|()| "ok".into()))
    }

    fn show(&mut self, conversation: String) -> String {
        self.with(|s| s.window(&conversation).map(|w| text_ui::render(&w)))
    }

    fn send(&mut self, conversation: String, text: String) -> String {
        self.with(|s| s.send(&conversation, &text).map(|()| "ok".into()))
    }

    fn changes(&mut self) -> i64 {
        CHANGES.load(std::sync::atomic::Ordering::Relaxed)
    }
}

#[unsafe(no_mangle)]
pub extern "Rust" fn logos_module_install() {
    install::<Matrix>();
}
