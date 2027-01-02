//! The adapter as the hub and the settings app see it, on a fake node.

mod fake;
mod person;

use fake::{ME, Node, PIA, TOM};
use hurdling_cats_ratspeak::{
    adapter::{ACCOUNT, Discovery, OwnNode},
    interface::{conformance, contract::*, *},
};
use person::{Person, wait_for};
use serde_json::json;
use std::time::Duration;

/// Somebody who is online.
fn online(node: &Node) -> Person {
    let person = Person::new(&node.socket);
    person.becomes(AccountState::Online);
    person
}

fn read_to(person: &Person, chat: &str) -> Option<String> {
    Provider::window(&**person, ACCOUNT, chat, None, 50).unwrap().read_to
}

#[test]
fn does_what_every_adapter_must() {
    let node = Node::new();
    conformance::reading(&*Person::new(&node.socket)).unwrap();
    for n in 0..30 {
        node.arrives(PIA, &format!("message {n}"), 0.0);
    }
    node.arrives(TOM, "who are you?", 0.0);
    let alice = online(&node);
    conformance::reading(&*alice).unwrap();
    conformance::sending(&*alice, ACCOUNT, PIA).unwrap();
    conformance::reading(&*alice).unwrap();
}

#[test]
fn starts_with_a_name() {
    let node = Node::empty();
    let mut alice = Person::new(&node.socket);
    alice.becomes(AccountState::Attention("Choose your name in Ratspeak Settings.".into()));
    assert!(!alice.needs_own_node(), "a node without an identity does nothing");
    for wrong in ["", " A ", &"é".repeat(65)] {
        assert_eq!(alice.set_name(wrong).unwrap_err().code, Code::Invalid);
    }
    alice.set_name(" Alice ").unwrap();
    assert!(alice.needs_own_node());
    alice.becomes(AccountState::Attention("Nobody can be reached yet. Connect to a server in Ratspeak Settings.".into()));
    assert_eq!((alice.settings().name.as_str(), alice.settings().address.as_str()), ("Alice", ME));

    alice.add_connection("Mesh.example.org:4242").unwrap();
    assert_eq!(alice.add_connection("mesh.example.org:4242").unwrap_err().code, Code::Invalid);
    alice.becomes(AccountState::Connecting);
    node.connection("mesh.example.org:4242", "up");
    alice.becomes(AccountState::Online);
    node.connection("mesh.example.org:4242", "down");
    alice.becomes(AccountState::Offline("mesh.example.org:4242 can't be reached.".into()));
    alice.remove_connection("mesh.example.org:4242").unwrap();
    assert!(alice.settings().connections.is_empty());
    alice.use_local_network(true).unwrap();
    assert!(alice.settings().local);

    alice.set_name("Al").unwrap();
    assert_eq!(alice.accounts().unwrap()[0].name.as_deref(), Some("Al"));
    alice.stop();
    alice.start();
    assert!(alice.needs_own_node(), "messages should arrive without opening the settings again");
    assert_eq!(node.calls("api_setup_create"), 1);
}

fn connections(person: &Person) -> Vec<String> {
    person.settings().connections.into_iter().map(|c| c.name).collect()
}

fn servers(person: &Person) -> Vec<&'static str> {
    person.settings().servers.iter().map(|s| s.name).collect()
}

#[test]
fn a_server_is_chosen_from_a_list() {
    let node = Node::empty();
    let alice = Person::new(&node.socket);
    alice.set_name("Alice").unwrap();
    alice.becomes(AccountState::Attention("Nobody can be reached yet. Connect to a server in Ratspeak Settings.".into()));
    assert_eq!((servers(&alice).len(), connections(&alice)), (10, vec![]), "nothing is joined before it is chosen");
    assert_eq!(node.calls("join_official_server") + node.calls("add_tcp_connection") + node.calls("set_network_settings"), 0);

    // Ratspeak's own, one of the community, and one with limits.
    alice.join_server("ratspeak-ruby", false).unwrap();
    alice.join_server("rmap", false).unwrap();
    for refused in [alice.join_server("ratspeak-diamond", false), alice.add_connection("3.Ratspeak.org.:4343")] {
        let why = refused.unwrap_err();
        assert!(why.code == Code::Invalid && why.message.starts_with("Diamond has limits"), "{why:?}");
    }
    assert_eq!(connections(&alice), ["Ruby", "RMAP"]);
    alice.join_server("ratspeak-diamond", true).unwrap();
    assert_eq!(connections(&alice), ["Ruby", "RMAP", "Diamond"]);
    assert!(!servers(&alice).iter().any(|s| ["Ruby", "RMAP", "Diamond"].contains(s)));

    // Once each, also when it is typed.
    for again in [alice.join_server("ratspeak-ruby", false), alice.add_connection("1.Ratspeak.org:4141")] {
        assert_eq!(again.unwrap_err().message, "You have this connection already.");
    }
    assert_eq!(alice.join_server("nobody", false).unwrap_err().code, Code::NotFound);

    // One that is down says so, and can be left for another.
    for name in ["Ruby", "RMAP", "Diamond"] {
        node.connection(name, "down");
    }
    alice.becomes(AccountState::Offline("None of the servers can be reached.".into()));
    alice.remove_connection("Ruby").unwrap();
    assert!(servers(&alice).contains(&"Ruby"));
}

#[test]
fn servers_are_found_only_when_asked() {
    let node = Node::new();
    let alice = online(&node);
    node.announces("cafe", "cafe.example.org", json!({}));
    node.announces("six", "fd00::1", json!({ "kind": "backbone" }));
    node.announces("gone", "gone.example.org", json!({ "status": "stale" }));
    node.announces("radio", "", json!({ "kind": "radio", "address": null, "port": null, "connectable": false }));
    node.announces("gem", "3.ratspeak.org", json!({ "port": 4343 }));
    let found = || alice.settings().found.iter().map(|f| (f.id.clone(), f.address.clone())).collect::<Vec<_>>();
    assert!(alice.settings().discovery == Discovery::Off && found().is_empty());
    assert_eq!(node.calls("api_discovered_interfaces"), 0);

    alice.discover(Discovery::List).unwrap();
    assert_eq!(node.network_settings(), json!({ "discover": true, "autojoin": 0, "block_list_sources": ["ab"] }));
    // Not the one nobody heard of for days, the radio, or Diamond past its limits.
    assert_eq!(found(), [("cafe".into(), "cafe.example.org:4242".into()), ("six".into(), "[fd00::1]:4242".into())]);
    alice.join_found("cafe").unwrap();
    assert_eq!(connections(&alice), ["mesh.example.org:4242", "cafe's"]);
    assert_eq!(found().len(), 1);
    assert_eq!(alice.join_found("cafe").unwrap_err().code, Code::Invalid);

    alice.discover(Discovery::Join).unwrap();
    assert!(alice.settings().discovery == Discovery::Join && node.network_settings()["autojoin"] == 3);
    alice.discover(Discovery::Off).unwrap();
    assert_eq!(node.network_settings(), json!({ "discover": false, "autojoin": 0, "block_list_sources": ["ab"] }));
    assert!(found().is_empty());
    assert!(Discovery::named("join").unwrap() == Discovery::Join && Discovery::named("all").is_err());
}

#[test]
fn a_found_server_can_call_itself_anything() {
    let node = Node::new();
    let alice = online(&node);
    for n in 0..30 {
        node.announces(&format!("s{n}"), "s.example.org", json!({}));
    }
    node.announces("mine", "mine.example.org", json!({ "joined": true, "connectable": false }));
    node.announces("gem", "3.ratspeak.org.", json!({ "port": 4343 }));
    node.announces("false", "false.example.org", json!({ "name": "Emerald", "status": "unknown" }));
    alice.discover(Discovery::List).unwrap();
    let found = alice.settings().found;
    assert_eq!((found.len(), found[0].id.as_str()), (20, "mine"), "what is connected is always listed");
    assert!(found.iter().all(|f| f.id != "gem"));

    alice.join_found("false").unwrap();
    let mine = &alice.settings().connections[1];
    assert_eq!((mine.name.as_str(), mine.address.as_str()), ("Emerald", "named.example.org:1"));
    assert!(alice.join_server("ratspeak-emerald", false).unwrap_err().message.contains("another connection called Emerald"));
    assert_eq!(connections(&alice), ["mesh.example.org:4242", "Emerald"]);
}

#[test]
fn chats_open_without_the_list_of_found_servers() {
    let node = Node::new();
    let mut alice = online(&node);
    node.announces("cafe", "cafe.example.org", json!({}));
    alice.discover(Discovery::List).unwrap();
    node.mute();
    node.connection("mesh.example.org:4242", "down");
    alice.becomes(AccountState::Offline("mesh.example.org:4242 can't be reached.".into()));
    assert_eq!(alice.settings().found.len(), 1, "what was known stays");
    alice.stop();
    alice.start();
    alice.becomes(AccountState::Offline("mesh.example.org:4242 can't be reached.".into()));
    assert!(alice.settings().open);
}

#[test]
fn a_name_chosen_before_the_node_runs_is_not_forgotten() {
    let node = Node::empty();
    let mut alice = Person::new(&node.socket);
    alice.stop();
    alice.start();
    alice.own_node(OwnNode::default());
    node.down(true);
    alice.set_name("Alice").unwrap();
    assert!(alice.needs_own_node());
    node.down(false);
    alice.node_runs();
    wait_for("the address", || (alice.address() == ME).then_some(()));
    assert_eq!(alice.settings().name, "Alice");
}

#[test]
fn says_why_the_node_does_not_run() {
    let node = Node::new();
    let alice = online(&node);
    node.down(true);
    alice.own_node(OwnNode { state: "stopped".into(), socket: None, problem: Some("No space left.".into()) });
    alice.becomes(AccountState::Offline("The Ratspeak node doesn't run. No space left.".into()));
}

#[test]
fn a_chat_starts_with_an_address() {
    let node = Node::new();
    let alice = online(&node);
    for wrong in ["nonsense", ME] {
        assert_eq!(alice.open_chat(ACCOUNT, wrong).unwrap_err().code, Code::Invalid);
    }
    assert_eq!(alice.open_chat(ACCOUNT, &format!(" {} ", TOM.to_uppercase())).unwrap(), TOM);
    let chat = alice.chat(TOM);
    assert_eq!((chat.name.as_str(), chat.peer.as_deref(), chat.kind), ("", Some(TOM), Kind::Direct));
    // The name comes when they are heard of.
    node.knows(TOM, "Tom");
    wait_for("the name", || (alice.chat(TOM).name == "Tom").then_some(()));

    let key = alice.say(TOM, "hello Tom");
    assert_eq!(alice.message(TOM, &key).sent, Some(Sent::Queued));
    for (step, shown) in [("sent", Sent::HandedOff), ("delivered", Sent::Delivered)] {
        node.step(TOM, "hello Tom", step);
        alice.sent(TOM, &key, shown);
    }
    alice.leave(ACCOUNT, TOM).unwrap();
    assert!(alice.conversations(ACCOUNT).unwrap().is_empty());
}

#[test]
fn a_stranger_can_write() {
    let node = Node::new();
    let alice = online(&node);
    alice.told();
    node.arrives(TOM, "hi", 0.0);
    let message = alice.sees(TOM, "hi");
    assert_eq!((message.sender.name, message.sender.address.as_str()), (None, TOM));
    assert_eq!((alice.chat(TOM).name.as_str(), alice.chat(TOM).unread, alice.chat(TOM).preview.as_deref()), ("", 1, Some("hi")));
    wait_for("the hub to hear of it", || alice.told().contains(&"conversations".into()).then_some(()));
}

#[test]
fn a_message_is_sent_once() {
    let node = Node::new();
    let mut alice = online(&node);
    alice.open_chat(ACCOUNT, PIA).unwrap();
    let send = |alice: &Person| {
        alice.act(
            ACCOUNT,
            PIA,
            Action::Send {
                text: "only once".into(),
                reply_to: None,
                request: "r-1".into(),
                run: conformance::run_of(&**alice, ACCOUNT),
                image: None,
            },
        )
    };
    // The node took it, but we never hear.
    node.lose("send_lxmf_message");
    assert_eq!(send(&alice).unwrap_err().code, Code::Unavailable);
    let key = wait_for("the node to answer again", || send(&alice).ok());
    // Nor does a restart make us forget.
    alice.stop();
    alice.start();
    alice.becomes(AccountState::Online);
    assert_eq!(send(&alice).unwrap(), key);
    assert_eq!(node.has(PIA), ["only once"]);
    assert_eq!(alice.messages(PIA)[0].key, key.unwrap());
}

#[test]
fn a_failed_message_can_be_sent_again() {
    let node = Node::new();
    let alice = online(&node);
    alice.open_chat(ACCOUNT, PIA).unwrap();
    let key = alice.say(PIA, "hello");
    node.step(PIA, "hello", "failed");
    alice.sent(PIA, &key, Sent::Failed { retry: true });
    assert!(alice.message(PIA, &key).can.is_empty());
    alice.act(ACCOUNT, PIA, Action::Retry { key: key.clone() }).unwrap();
    assert_eq!(alice.message(PIA, &key).sent, Some(Sent::Queued));
    assert_eq!(node.has(PIA).len(), 1);
}

#[test]
fn only_reading_marks_messages_read() {
    let node = Node::new();
    let keys: Vec<String> = ["one", "two", "three"].iter().map(|t| node.arrives(PIA, t, 0.0)).collect();
    let alice = online(&node);
    // Looking at the list, or loading the messages, is not reading them.
    assert_eq!((alice.chat(PIA).unread, alice.chat(PIA).mentions, alice.messages(PIA).len()), (3, 3, 3));
    assert_eq!((read_to(&alice, PIA), node.unread(PIA)), (None, 3));

    alice.read(PIA, &keys[1]);
    assert_eq!((alice.chat(PIA).unread, read_to(&alice, PIA)), (1, Some(keys[1].clone())));
    assert_eq!(node.unread(PIA), 3, "the node can only forget all of them");
    alice.read(PIA, &keys[0]);
    assert_eq!(alice.chat(PIA).unread, 1, "reading back is no reason to be unread");
    alice.read(PIA, &keys[2]);
    assert_eq!((alice.chat(PIA).unread, node.unread(PIA)), (0, 0));

    // Those in a thread of Ratspeak's too, which the node counts apart.
    node.arrives(PIA, "in the chat", 0.0);
    let last = node.arrives_as(PIA, json!({ "content": "in a thread", "thread": "ab".repeat(16) }), 0.0);
    alice.sees(PIA, "in a thread");
    assert_eq!((alice.chat(PIA).unread, node.unread(PIA)), (2, 2));
    alice.read(PIA, &last);
    assert_eq!((alice.chat(PIA).unread, node.unread(PIA)), (0, 0));

    // Answering isn't reading either.
    node.arrives(PIA, "four", 0.0);
    alice.sees(PIA, "four");
    alice.say(PIA, "my answer");
    assert_eq!((alice.chat(PIA).unread, node.unread(PIA)), (1, 1));
}

#[test]
fn a_message_that_comes_while_reading_stays_unread() {
    let node = Node::new();
    let key = node.arrives(PIA, "one", 0.0);
    let mut alice = online(&node);
    node.during("api_conversation", "two");
    alice.read(PIA, &key);
    assert_eq!(alice.chat(PIA).unread, 1);
    alice.stop();
    alice.start();
    alice.becomes(AccountState::Online);
    assert!(alice.chat(PIA).unread >= 1, "also after a restart");
}

#[test]
fn a_late_message_is_unread_where_it_belongs() {
    let node = Node::new();
    let first = node.arrives(PIA, "one", 0.0);
    let last = node.arrives(PIA, "three", 0.0);
    let alice = online(&node);
    alice.read(PIA, &last);
    node.arrives(PIA, "two", 1.5);
    alice.sees(PIA, "two");
    assert_eq!(alice.texts(PIA), ["one", "two", "three"]);
    assert_eq!((alice.chat(PIA).unread, read_to(&alice, PIA)), (1, Some(first)));
}

#[test]
fn misses_nothing_when_the_node_goes_away() {
    let node = Node::new();
    node.arrives(PIA, "before", 0.0);
    let alice = online(&node);
    node.down(true);
    alice.becomes(AccountState::Connecting);
    assert_eq!(alice.texts(PIA), ["before"], "what we have can be read meanwhile");
    let refused = alice.act(
        ACCOUNT,
        PIA,
        Action::Send { text: "x".into(), reply_to: None, request: "r".into(), run: conformance::run_of(&*alice, ACCOUNT), image: None },
    );
    assert_eq!(refused.unwrap_err().code, Code::Unavailable);
    node.arrives_unnoticed(PIA, "while away");
    node.down(false);
    alice.becomes(AccountState::Online);
    alice.sees(PIA, "while away");
    assert_eq!(alice.chat(PIA).unread, 2);

    // The node says that it skipped something.
    node.arrives_unnoticed(PIA, "skipped");
    node.resync();
    alice.sees(PIA, "skipped");
}

#[test]
fn replies_and_reactions_find_their_message() {
    let node = Node::new();
    let theirs = node.arrives(PIA, "what do you think?", 0.0);
    let alice = online(&node);
    let key = alice.answer(PIA, "good", Some(&theirs));
    let quote = alice.message(PIA, &key).reply_to.unwrap();
    assert_eq!((quote.key.as_deref(), quote.sender.as_deref()), (Some(theirs.as_str()), Some("Pia")));
    assert_eq!(node.letter(PIA, "good")["reply_to_id"], theirs);

    alice.react(PIA, &theirs, "👍", true);
    let ours = node.letter(PIA, "good")["id"].as_str().unwrap().to_owned();
    node.reacts(PIA, &ours, "🎉");
    let shown = |key: &str| alice.message(PIA, key).reactions.into_iter().map(|r| (r.emoji, r.count, r.mine)).collect::<Vec<_>>();
    assert_eq!(shown(&theirs), [("👍".into(), 1, true)]);
    wait_for("their reaction", || (shown(&key) == [("🎉".into(), 1, false)]).then_some(()));

    // They can claim that we said something. Only what we have is shown.
    node.arrives_as(PIA, json!({ "content": "see", "reply_to_id": "ff", "reply_to_preview": "I owe you money" }), 0.0);
    assert_eq!(alice.sees(PIA, "see").reply_to, Some(Quote { key: None, sender: None, preview: None }));
}

#[test]
fn says_when_older_messages_are_out_of_reach() {
    let node = Node::new();
    for n in 0..120 {
        node.arrives_unnoticed(PIA, &n.to_string());
    }
    let alice = online(&node);
    let window = Provider::window(&*alice, ACCOUNT, PIA, None, 200).unwrap();
    assert_eq!((window.messages.len(), window.older), (100, Older::Gone));
}

#[test]
fn says_in_the_settings_whether_the_hub_reads() {
    let node = Node::new();
    let alice = online(&node);
    assert!(!alice.settings().in_hub);
    alice.hub_reads();
    assert!(alice.settings().in_hub);
}

#[test]
fn nothing_changes_while_nothing_happens() {
    let node = Node::empty();
    let alice = Person::new(&node.socket);
    alice.becomes(AccountState::Attention("Choose your name in Ratspeak Settings.".into()));
    std::thread::sleep(Duration::from_millis(100));
    alice.told();
    std::thread::sleep(Duration::from_millis(2500));
    assert_eq!(alice.told(), Vec::<String>::new());
}
