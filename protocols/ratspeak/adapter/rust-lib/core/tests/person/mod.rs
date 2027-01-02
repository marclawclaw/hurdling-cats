//! A person at a computer, with files of their own and any node.

use hurdling_cats_ratspeak::{
    Events,
    adapter::{ACCOUNT, Adapter, OwnNode},
    interface::{contract::*, *},
};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};

#[derive(Default)]
struct Heard(Mutex<Vec<String>>);

impl Events for Heard {
    fn accounts_changed(&self) {
        self.0.lock().unwrap().push("accounts".into());
    }
    fn conversations_changed(&self, _: &str) {
        self.0.lock().unwrap().push("conversations".into());
    }
    fn changed(&self, _: &str, conversation: &str) {
        self.0.lock().unwrap().push(conversation.into());
    }
    fn settings_changed(&self) {
        self.0.lock().unwrap().push("settings".into());
    }
}

pub struct Person {
    adapter: Option<Adapter>,
    dir: PathBuf,
    socket: PathBuf,
    heard: Arc<Heard>,
}

impl std::ops::Deref for Person {
    type Target = Adapter;
    fn deref(&self) -> &Adapter {
        self.adapter.as_ref().expect("the adapter is running")
    }
}

pub fn wait_for<T>(what: &str, look: impl FnMut() -> Option<T>) -> T {
    wait(Duration::from_secs(60), what, look)
}

/// For what a node does once a minute, and we look at once a minute.
#[allow(dead_code)]
pub fn wait_for_minutes<T>(what: &str, look: impl FnMut() -> Option<T>) -> T {
    wait(Duration::from_secs(180), what, look)
}

fn wait<T>(most: Duration, what: &str, mut look: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(t) = look() {
            return t;
        }
        assert!(start.elapsed() < most, "still waiting: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

pub fn text(m: &Message) -> Option<String> {
    match &m.body {
        Body::Text { plain, .. } => Some(plain.clone()),
        _ => None,
    }
}

// The two suites use different parts of it.
#[allow(dead_code)]
impl Person {
    pub fn new(socket: &Path) -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!("hc-ratspeak-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).unwrap();
        let mut person = Self { adapter: None, dir, socket: socket.into(), heard: Default::default() };
        person.start();
        person
    }

    pub fn start(&mut self) {
        self.adapter = Some(Adapter::open(&self.dir, self.heard.clone()));
        self.node_runs();
    }

    pub fn stop(&mut self) {
        self.adapter = None;
    }

    pub fn node_runs(&self) {
        self.own_node(OwnNode { state: "running".into(), socket: Some(self.socket.clone()), problem: None });
    }

    pub fn state(&self) -> AccountState {
        self.accounts().unwrap()[0].state.clone()
    }

    pub fn becomes(&self, wanted: AccountState) {
        wait_for(&format!("the account to be {wanted:?}, not {:?}", self.state()), || (self.state() == wanted).then_some(()));
    }

    pub fn address(&self) -> String {
        self.accounts().unwrap()[0].address.clone()
    }

    pub fn chat(&self, id: &str) -> Conversation {
        self.conversations(ACCOUNT).unwrap().into_iter().find(|c| c.id == id).expect("the chat is listed")
    }

    pub fn messages(&self, id: &str) -> Vec<Message> {
        let window = Provider::window(&**self, ACCOUNT, id, None, 200).unwrap();
        check::window(&window).unwrap();
        window.messages
    }

    pub fn texts(&self, id: &str) -> Vec<String> {
        self.messages(id).iter().filter_map(text).collect()
    }

    pub fn say(&self, id: &str, text: &str) -> String {
        self.answer(id, text, None)
    }

    pub fn answer(&self, id: &str, text: &str, to: Option<&str>) -> String {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let request = format!("r{}", COUNT.fetch_add(1, Ordering::Relaxed));
        self.act(
            ACCOUNT,
            id,
            Action::Send {
                text: text.into(),
                reply_to: to.map(Into::into),
                request,
                run: conformance::run_of(&**self, ACCOUNT),
                image: None,
            },
        )
        .unwrap()
        .unwrap()
    }

    pub fn react(&self, id: &str, key: &str, emoji: &str, on: bool) {
        self.act(ACCOUNT, id, Action::React { key: key.into(), emoji: emoji.into(), on }).unwrap();
    }

    pub fn read(&self, id: &str, key: &str) {
        self.act(ACCOUNT, id, Action::MarkRead { key: key.into() }).unwrap();
    }

    pub fn message(&self, id: &str, key: &str) -> Message {
        self.messages(id).into_iter().find(|m| m.key == key).expect("the message is there")
    }

    /// Waits until a text can be read, and answers its message.
    pub fn sees(&self, id: &str, wanted: &str) -> Message {
        wait_for(&format!("{wanted:?}"), || {
            // Nobody has the chat before its first message.
            let window = Provider::window(&**self, ACCOUNT, id, None, 200).ok()?;
            window.messages.into_iter().find(|m| text(m).as_deref() == Some(wanted))
        })
    }

    pub fn sent(&self, id: &str, key: &str, wanted: Sent) {
        wait_for(&format!("{key} to be {wanted:?}"), || (self.message(id, key).sent == Some(wanted.clone())).then_some(()));
    }

    pub fn told(&self) -> Vec<String> {
        std::mem::take(&mut self.heard.0.lock().unwrap())
    }
}

impl Drop for Person {
    fn drop(&mut self) {
        self.adapter = None;
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
