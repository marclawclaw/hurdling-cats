//! The adapter against real Ratspeak nodes, with Ratspeak's own `ratspeakctl` as the other person.
//!
//! `experiments/ratspeak/live.sh` runs this where nothing but this computer can be reached.

mod person;

use hurdling_cats_ratspeak::{
    adapter::{ACCOUNT, Discovery},
    interface::{conformance, contract::*, *},
};
use person::{Person, wait_for, wait_for_minutes};
use serde_json::{Value, json};
use std::{
    fs::File,
    net::TcpListener,
    path::PathBuf,
    process::{Child, Command, Stdio},
};

fn program(name: &str) -> Command {
    Command::new(std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set: run experiments/ratspeak/live.sh")))
}

const ALONE: &str = "Nobody can be reached yet. Connect to a server in Ratspeak Settings.";

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

struct Daemon {
    dir: tempfile::TempDir,
    child: Child,
}

impl Daemon {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let child = Self::spawn(&dir);
        let daemon = Self { dir, child };
        daemon.wait();
        daemon
    }

    fn spawn(dir: &tempfile::TempDir) -> Child {
        let log = File::options().create(true).append(true).open(dir.path().join("out.log")).unwrap();
        let mut node = program("HC_RATSPEAKD");
        node.arg("--data-dir").arg(dir.path().join("data")).env("HOME", dir.path()).env("XDG_RUNTIME_DIR", dir.path());
        node.stdin(Stdio::null()).stdout(log.try_clone().unwrap()).stderr(log).spawn().unwrap()
    }

    fn socket(&self) -> PathBuf {
        self.dir.path().join("data/.ratspeak-host.sock")
    }

    fn wait(&self) {
        wait_for("the node to start", || self.try_ask("api_identity", json!({})).ok());
    }

    fn stop(&mut self) {
        Command::new("kill").arg(self.child.id().to_string()).status().unwrap();
        self.child.wait().unwrap();
    }

    fn start(&mut self) {
        self.child = Self::spawn(&self.dir);
        self.wait();
    }

    fn try_ask(&self, call: &str, payload: Value) -> std::result::Result<Value, String> {
        let mut ctl = program("HC_RATSPEAKCTL");
        ctl.arg("--data-dir").arg(self.dir.path().join("data")).args([call, &payload.to_string()]);
        let said = ctl.env("HOME", self.dir.path()).env("XDG_RUNTIME_DIR", self.dir.path()).output().unwrap();
        match said.status.success() {
            true => Ok(serde_json::from_slice(&said.stdout).unwrap_or(Value::Null)),
            false => Err(String::from_utf8_lossy(&said.stderr).into()),
        }
    }

    fn ask(&self, call: &str, payload: Value) -> Value {
        self.try_ask(call, payload).unwrap_or_else(|why| panic!("{call}: {why}"))
    }

    /// Gives the person at `ratspeakctl` a name, and lets others connect to their node. Answers their address and the port.
    fn person(&self, name: &str) -> (String, u16) {
        let address = self.named(name);
        (address, self.takes_connections("here", json!({})))
    }

    fn named(&self, name: &str) -> String {
        let made = self.ask("api_setup_create", json!({ "displayName": name }));
        self.ask("api_setup_restart", json!({}));
        made["lxmf_hash"].as_str().unwrap().into()
    }

    fn takes_connections(&self, name: &str, more: Value) -> u16 {
        let port = free_port();
        let mut server = json!({ "args": { "name": name, "listen_ip": "0.0.0.0", "listen_port": port } });
        server["args"].as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        wait_for("the node to take connections", || self.try_ask("add_tcp_server", server.clone()).ok());
        port
    }

    fn say(&self, to: &str, text: &str) {
        self.ask("send_lxmf_message", json!({ "args": { "dest_hash": to, "content": text } }));
    }

    fn letters(&self, with: &str) -> Vec<Value> {
        self.ask("api_conversation", json!({ "destHash": with })).as_array().cloned().unwrap_or_default()
    }

    /// Waits until a text has come, and answers its message.
    fn sees(&self, from: &str, text: &str) -> Value {
        wait_for(&format!("Pia to get {text:?}"), || self.letters(from).into_iter().find(|l| l["content"] == text))
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if std::thread::panicking() {
            eprintln!("{}", std::fs::read_to_string(self.dir.path().join("out.log")).unwrap_or_default());
        }
    }
}

#[test]
#[ignore = "needs two real nodes: run experiments/ratspeak/live.sh"]
fn two_people_chat() {
    let (mut hers, theirs) = (Daemon::new(), Daemon::new());
    let (pia, port) = theirs.person("Pia");
    let server = format!("127.0.0.1:{port}");

    // From nothing to being online, as in the settings app.
    let mut alice = Person::new(&hers.socket());
    alice.becomes(AccountState::Attention("Choose your name in Ratspeak Settings.".into()));
    alice.set_name("Alice").unwrap();
    alice.becomes(AccountState::Attention(ALONE.into()));
    // Here is no network but loopback, so the node can't do it.
    assert_eq!(alice.use_local_network(true).unwrap_err().code, Code::Failed);
    assert!(!alice.settings().local);
    alice.add_connection("127.0.0.1:1").unwrap();
    alice.becomes(AccountState::Offline("127.0.0.1:1 can't be reached.".into()));
    alice.remove_connection("127.0.0.1:1").unwrap();
    alice.add_connection(&server).unwrap();
    alice.becomes(AccountState::Online);
    let me = alice.address();
    assert_eq!(alice.settings().connections[0].name, server);

    // A chat with an address.
    assert_eq!(alice.open_chat(ACCOUNT, &me).unwrap_err().code, Code::Invalid);
    assert_eq!(alice.open_chat(ACCOUNT, "nonsense").unwrap_err().code, Code::Invalid);
    alice.open_chat(ACCOUNT, &pia).unwrap();
    let key = alice.say(&pia, "hello Pia");
    alice.sent(&pia, &key, Sent::Delivered);
    let received = theirs.sees(&me, "hello Pia")["id"].clone();

    // They answer, react and are not marked as read by it.
    theirs.ask("send_reaction", json!({ "args": { "dest_hash": me, "message_id": received, "emoji": "👍" } }));
    let reply = json!({ "dest_hash": me, "content": "hi Alice", "reply_to_id": received, "reply_to_preview": "hello Pia" });
    theirs.ask("send_lxmf_reply", json!({ "args": reply }));
    let answer = alice.sees(&pia, "hi Alice");
    assert_eq!(answer.reply_to.unwrap().key.as_ref(), Some(&key));
    wait_for("the reaction", || alice.message(&pia, &key).reactions.first().cloned().filter(|r| r.emoji == "👍" && !r.mine));
    wait_for("the name", || (alice.chat(&pia).name == "Pia").then_some(()));
    assert_eq!(alice.chat(&pia).unread, 1);

    // We answer and react.
    alice.answer(&pia, "how are you?", Some(&answer.key));
    let asked = theirs.sees(&me, "how are you?");
    assert_eq!(asked["reply_to_id"], theirs.sees(&me, "hi Alice")["id"]);
    alice.react(&pia, &answer.key, "🎉", true);
    wait_for("Pia to see the reaction", || theirs.sees(&me, "hi Alice")["reactions"].as_array().filter(|r| !r.is_empty()).map(drop));
    alice.react(&pia, &answer.key, "🎉", false);
    wait_for("the reaction to go", || theirs.sees(&me, "hi Alice")["reactions"].as_array().filter(|r| r.is_empty()).map(drop));

    // A restart of both changes nothing, and reading does.
    let before = alice.messages(&pia);
    alice.stop();
    hers.stop();
    hers.start();
    alice.start();
    alice.becomes(AccountState::Online);
    let keys = |messages: &[Message]| messages.iter().map(|m| m.key.clone()).collect::<Vec<_>>();
    assert_eq!((keys(&alice.messages(&pia)), alice.address()), (keys(&before), me.clone()));
    assert_eq!(alice.chat(&pia).unread, 1);
    alice.read(&pia, keys(&before).last().unwrap());
    alice.stop();
    alice.start();
    alice.becomes(AccountState::Online);
    assert_eq!(alice.chat(&pia).unread, 0);

    // What is written while the node is away goes nowhere, and what others write then arrives later.
    hers.stop();
    alice.becomes(AccountState::Connecting);
    let send = Action::Send {
        text: "once".into(),
        reply_to: None,
        request: "r-once".into(),
        run: conformance::run_of(&*alice, ACCOUNT),
        image: None,
    };
    assert_eq!(alice.act(ACCOUNT, &pia, send.clone()).unwrap_err().code, Code::Unavailable);
    hers.start();
    alice.becomes(AccountState::Online);
    let key = alice.act(ACCOUNT, &pia, send.clone()).unwrap().unwrap();
    assert_eq!(alice.act(ACCOUNT, &pia, send).unwrap().as_ref(), Some(&key));
    alice.sent(&pia, &key, Sent::Delivered);
    assert_eq!(theirs.letters(&me).iter().filter(|l| l["content"] == "once").count(), 1);
    theirs.say(&me, "back again");
    alice.sees(&pia, "back again");
    assert_eq!(alice.chat(&pia).unread, 1);

    // In a thread that they made in Ratspeak.
    let thread = "ab".repeat(16);
    theirs.ask("send_lxmf_message", json!({ "args": { "dest_hash": me, "content": "in a thread", "thread": thread } }));
    let there = alice.sees(&pia, "in a thread").key;
    assert_eq!((alice.conversations(ACCOUNT).unwrap().len(), alice.chat(&pia).unread), (1, 2));
    alice.answer(&pia, "in it too", Some(&there));
    assert_eq!(theirs.sees(&me, "in it too")["thread"], thread);
    alice.read(&pia, &there);
    alice.stop();
    alice.start();
    alice.becomes(AccountState::Online);
    assert_eq!(alice.chat(&pia).unread, 0);

    conformance::reading(&*alice).unwrap();
    conformance::sending(&*alice, ACCOUNT, &pia).unwrap();

    alice.leave(ACCOUNT, &pia).unwrap();
    assert!(alice.conversations(ACCOUNT).unwrap().is_empty());
    theirs.say(&me, "are you there?");
    alice.sees(&pia, "are you there?");
    assert_eq!(alice.messages(&pia).len(), 1, "what was deleted stays deleted");
}

/// An address that a node agrees to announce, which loopback's own is not. `live.sh` gives it to the test's own network.
const ANNOUNCED: &str = "10.9.9.9";

#[test]
#[ignore = "needs two real nodes: run experiments/ratspeak/live.sh"]
fn servers_are_chosen_and_found() {
    let (hers, theirs) = (Daemon::new(), Daemon::new());
    let (pia, port) = theirs.person("Pia");
    let announced = theirs.takes_connections("Cat cafe", json!({ "discoverable": true, "reachable_on": ANNOUNCED }));

    let alice = Person::new(&hers.socket());
    alice.set_name("Alice").unwrap();
    alice.becomes(AccountState::Attention(ALONE.into()));
    assert!(alice.settings().connections.is_empty(), "nothing is joined before it is chosen");

    // The node knows every server of our list at the address we have, or it would stay on offer. None can be reached here.
    for server in alice.settings().servers {
        alice.join_server(server.id, true).unwrap();
        assert!(alice.settings().servers.iter().all(|s| s.id != server.id), "the node doesn't know {}", server.name);
    }
    alice.becomes(AccountState::Offline("None of the servers can be reached.".into()));
    for connection in alice.settings().connections {
        alice.remove_connection(&connection.name).unwrap();
    }
    assert_eq!(alice.settings().servers.len(), 10);

    // The first connection leads to a server that Pia announces, and that one alone is enough to chat.
    let first = format!("127.0.0.1:{port}");
    alice.add_connection(&first).unwrap();
    alice.becomes(AccountState::Online);
    alice.discover(Discovery::List).unwrap();
    alice.becomes(AccountState::Online);
    let found = wait_for_minutes("the announced server", || alice.settings().found.first().cloned());
    assert_eq!((found.address, found.joined), (format!("{ANNOUNCED}:{announced}"), false));
    alice.join_found(&found.id).unwrap();
    alice.remove_connection(&first).unwrap();
    alice.becomes(AccountState::Online);
    assert_eq!((alice.settings().connections.len(), alice.settings().found.len()), (1, 0));
    alice.open_chat(ACCOUNT, &pia).unwrap();
    let key = alice.say(&pia, "through the cafe");
    alice.sent(&pia, &key, Sent::Delivered);

    // Off again, and nothing is listed.
    alice.discover(Discovery::Off).unwrap();
    assert!(alice.settings().discovery == Discovery::Off && alice.settings().found.is_empty());
    alice.becomes(AccountState::Online);
}

#[test]
#[ignore = "needs two real nodes: run experiments/ratspeak/live.sh"]
fn found_servers_are_joined_when_asked() {
    let (hers, theirs) = (Daemon::new(), Daemon::new());
    let (pia, port) = theirs.person("Pia");
    // The node joins only servers of one kind, and only those that pass on what others send.
    theirs.ask("set_transport_mode", json!({ "args": { "mode": "on" } }));
    let announced = free_port();
    let relay =
        json!({ "name": "Relay", "listen_ip": "0.0.0.0", "listen_port": announced, "discoverable": true, "reachable_on": ANNOUNCED });
    theirs.ask("add_backbone_server", json!({ "args": relay }));

    let alice = Person::new(&hers.socket());
    alice.set_name("Alice").unwrap();
    alice.becomes(AccountState::Attention(ALONE.into()));
    let first = format!("127.0.0.1:{port}");
    alice.add_connection(&first).unwrap();
    alice.discover(Discovery::Join).unwrap();
    let joined = wait_for_minutes("a server to be joined", || alice.settings().found.iter().find(|f| f.joined).cloned());
    assert_eq!(joined.address, format!("{ANNOUNCED}:{announced}"));
    alice.remove_connection(&first).unwrap();
    alice.becomes(AccountState::Online);
    alice.open_chat(ACCOUNT, &pia).unwrap();
    let key = alice.say(&pia, "through the relay");
    alice.sent(&pia, &key, Sent::Delivered);

    alice.discover(Discovery::Off).unwrap();
    alice.becomes(AccountState::Attention(ALONE.into()));
}
