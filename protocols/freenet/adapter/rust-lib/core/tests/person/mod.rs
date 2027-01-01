//! A person at a computer, with files of their own and any node.

use hurdling_cats_freenet::{
    Events,
    adapter::{ACCOUNT, Adapter},
    interface::{contract::*, *},
    node::Node,
};
use std::{
    path::PathBuf,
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

pub struct Person<N: Node + Clone> {
    adapter: Option<Adapter<N>>,
    pub dir: PathBuf,
    node: N,
    heard: Arc<Heard>,
}

impl<N: Node + Clone> std::ops::Deref for Person<N> {
    type Target = Adapter<N>;
    fn deref(&self) -> &Adapter<N> {
        self.adapter.as_ref().expect("the adapter is running")
    }
}

pub fn wait_for<T>(what: &str, mut look: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(t) = look() {
            return t;
        }
        assert!(start.elapsed() < Duration::from_secs(30), "still waiting: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

// The two suites use different parts of it.
#[allow(dead_code)]
impl<N: Node + Clone> Person<N> {
    pub fn new(node: &N, nickname: &str) -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!("hc-freenet-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).unwrap();
        // Chosen here, so that no test ever asks this computer's keyring.
        std::fs::write(dir.join("key"), [9; 32]).unwrap();
        std::fs::write(dir.join("key.json"), r#"{"id":"test","key_in":"file"}"#).unwrap();
        let mut person = Self { adapter: None, dir, node: node.clone(), heard: Default::default() };
        person.start();
        person.set_nickname(nickname).unwrap();
        // One that the person chose. Ours is tried by itself.
        person.set_node("7509").unwrap();
        person
    }

    pub fn start(&mut self) {
        let adapter = Adapter::open(&self.dir, self.heard.clone(), self.node.clone()).unwrap();
        wait_for("the files to open", || adapter.settings().open.then_some(()));
        self.adapter = Some(adapter);
    }

    pub fn stop(&mut self) {
        self.adapter = None;
    }

    pub fn online(&self) {
        wait_for("the node", || (self.accounts().unwrap()[0].state == AccountState::Online).then_some(()));
    }

    pub fn room(&self, id: &str) -> Conversation {
        self.conversations(ACCOUNT).unwrap().into_iter().find(|c| c.id == id).expect("the room is listed")
    }

    pub fn joined(&self, id: &str) {
        wait_for("being able to write", || (self.room(id).state == ConversationState::Joined).then_some(()));
    }

    pub fn messages(&self, id: &str) -> Vec<Message> {
        let window = Provider::window(&**self, ACCOUNT, id, None, 200).unwrap();
        check::window(&window).unwrap();
        window.messages
    }

    /// What can be read, without who came.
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

    pub fn message(&self, id: &str, key: &str) -> Message {
        self.messages(id).into_iter().find(|m| m.key == key).expect("the message is there")
    }

    /// Waits until a text can be read, and answers its message.
    pub fn sees(&self, id: &str, wanted: &str) -> Message {
        wait_for(&format!("{wanted:?}"), || self.messages(id).into_iter().find(|m| text(m).as_deref() == Some(wanted)))
    }

    pub fn sent(&self, id: &str, key: &str, wanted: Sent) {
        wait_for(&format!("{key} to be {wanted:?}"), || (self.message(id, key).sent == Some(wanted.clone())).then_some(()));
    }

    pub fn link(&self, id: &str) -> String {
        self.invite_link(ACCOUNT, id).unwrap().link
    }

    pub fn join(&self, link: &str) -> Result<String> {
        self.open_chat(ACCOUNT, link)
    }

    pub fn told(&self) -> Vec<String> {
        std::mem::take(&mut self.heard.0.lock().unwrap())
    }
}

pub fn text(m: &Message) -> Option<String> {
    match &m.body {
        Body::Text { plain, .. } => Some(plain.clone()),
        _ => None,
    }
}

impl<N: Node + Clone> Drop for Person<N> {
    fn drop(&mut self) {
        self.adapter = None;
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
