#![allow(dead_code)]

use hurdling_cats_interface::{contract::*, *};
use hurdling_cats_matrix::{
    Events,
    adapter::{Adapter, Login, Method, Settings},
};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

/// Counts what was announced.
#[derive(Default)]
pub struct Heard(Mutex<HashMap<String, usize>>);

impl Heard {
    fn add(&self, what: String) {
        *self.0.lock().unwrap().entry(what).or_default() += 1;
    }

    pub fn count(&self, what: &str) -> usize {
        self.0.lock().unwrap().get(what).copied().unwrap_or(0)
    }
}

impl Events for Heard {
    fn accounts_changed(&self) {
        self.add("accounts".into())
    }
    fn conversations_changed(&self, account: &str) {
        self.add(format!("conversations {account}"))
    }
    fn changed(&self, account: &str, conversation: &str) {
        self.add(format!("{account} {conversation}"))
    }
    fn settings_changed(&self) {
        self.add("settings".into())
    }
}

pub fn until<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    for _ in 0..400 {
        if let Some(t) = f() {
            return t;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    panic!("timed out waiting for {what}");
}

pub fn server() -> String {
    std::env::var("HOMESERVER").expect("HOMESERVER")
}

pub fn dir(name: &str) -> PathBuf {
    let d = PathBuf::from(std::env::var("LIVE_DIR").expect("LIVE_DIR")).join(name);
    std::fs::create_dir_all(&d).unwrap();
    d
}

pub struct Device {
    pub adapter: Adapter,
    pub heard: Arc<Heard>,
    pub me: String,
}

impl Device {
    /// Opens a directory, with whatever account is in it.
    pub fn open(name: &str) -> Self {
        let heard = Arc::new(Heard::default());
        let adapter = Adapter::open(&dir(name), heard.clone()).unwrap();
        let me = adapter.accounts().unwrap().first().map(|a| a.id.clone()).unwrap_or_default();
        Device { adapter, heard, me }
    }

    pub fn log_in(name: &str, user: &str) -> Self {
        Self::log_in_at(name, user, &server())
    }

    pub fn log_in_at(name: &str, user: &str, server: &str) -> Self {
        let mut d = Self::open(name);
        d.adapter.discover(server).unwrap();
        assert!(matches!(d.settled().login, Login::Ready { method: Method::Password, .. }), "{:?}", d.adapter.settings());
        d.adapter.login_password(user.into(), "pw".into()).unwrap();
        let s = d.settled();
        d.me = s.account.unwrap_or_else(|| panic!("not logged in: {:?}", s.error)).id;
        d.online();
        d
    }

    /// The settings once nothing is under way.
    pub fn settled(&self) -> Settings {
        until("the settings to settle", || Some(self.adapter.settings()).filter(|s| s.busy.is_none()))
    }

    /// Connected, verified or not.
    pub fn online(&self) {
        until("to be online", || matches!(self.state(), AccountState::Online | AccountState::Attention(_)).then_some(()));
    }

    pub fn state(&self) -> AccountState {
        self.adapter.accounts().unwrap()[0].state.clone()
    }

    pub fn conversation(&self, id: &str) -> Option<Conversation> {
        self.adapter.conversations(&self.me).ok()?.into_iter().find(|c| c.id == id)
    }

    pub fn window(&self, chat: &str) -> Window {
        let w = until("a window", || match self.adapter.window(&self.me, chat, None, 50) {
            Err(e) if e.code == Code::Unavailable => None,
            w => Some(w.unwrap()),
        });
        check::window(&w).unwrap();
        w
    }

    pub fn act(&self, chat: &str, action: Action) -> Option<String> {
        self.adapter.act(&self.me, chat, action).unwrap()
    }

    pub fn run(&self) -> String {
        conformance::run_of(&self.adapter, &self.me)
    }

    pub fn send(&self, chat: &str, text: &str) -> String {
        static N: AtomicU64 = AtomicU64::new(0);
        let request = N.fetch_add(1, Ordering::SeqCst).to_string();
        self.act(chat, Action::Send { text: text.into(), reply_to: None, request, run: self.run(), image: None }).unwrap()
    }

    pub fn see(&self, chat: &str, what: &str, ok: impl Fn(&Message) -> bool) -> Message {
        let mut last = None;
        for _ in 0..300 {
            let w = self.window(chat);
            if let Some(m) = w.messages.iter().find(|m| ok(m)) {
                return m.clone();
            }
            last = Some(w);
            std::thread::sleep(Duration::from_millis(100));
        }
        panic!("{} never saw {what}:\n{}", self.me, text_ui::render(&last.unwrap()));
    }

    pub fn see_text(&self, chat: &str, text: &str) -> Message {
        self.see(chat, text, |m| says(m, text))
    }
}

pub fn says(m: &Message, text: &str) -> bool {
    matches!(&m.body, Body::Text { plain, .. } if plain == text)
}

/// An encrypted chat both have joined, which may be from an earlier test.
pub fn chat(alice: &Device, bob: &Device) -> String {
    let chat = alice.adapter.open_chat(&alice.me, &bob.me).unwrap();
    if until("the invite", || bob.conversation(&chat)).state == ConversationState::Invited {
        bob.adapter.accept_invite(&bob.me, &chat).unwrap();
    }
    until("bob to join, encrypted", || {
        bob.conversation(&chat).filter(|c| c.state == ConversationState::Joined && c.security == "End-to-end encrypted")
    });
    chat
}
