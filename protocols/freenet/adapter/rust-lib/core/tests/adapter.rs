//! The adapter against a node that is made up, but follows River's rules.

#[path = "fake/mod.rs"]
mod fake;
#[path = "person/mod.rs"]
mod person;

use fake::{AUTHOR, Fake, Public, noise, place};
use freenet_migrate::pointer::{PointerFloor, PointerRecord, PointerResolver, pointer_signing_message};
use hurdling_cats_freenet::{
    adapter::{ACCOUNT, OwnNode},
    interface::{conformance, contract::*, *},
    node::Node,
    room::{GENERATION, earlier},
};
use person::{Person, wait_for};
use std::time::Duration;

fn two(node: &Fake) -> (Person<Fake>, Person<Fake>, String) {
    let (ann, ben) = (Person::new(node, "Ann"), Person::new(node, "Ben"));
    ann.online();
    let room = ann.create_group(ACCOUNT, "Garden").unwrap();
    assert_eq!(ben.join(&ann.link(&room)).unwrap(), room);
    ben.joined(&room);
    (ann, ben, room)
}

fn names(person: &Person<Fake>, room: &str) -> Vec<String> {
    person.members(ACCOUNT, room).unwrap().into_iter().filter_map(|m| m.name).collect()
}

#[test]
fn follows_the_contract() {
    let node = Fake::new();
    let (ann, ben, room) = two(&node);
    ben.say(&room, "hello");
    ann.sees(&room, "hello");
    conformance::reading(&*ann).unwrap();
    conformance::sending(&*ann, ACCOUNT, &room).unwrap();
    conformance::reading(&*ann).unwrap();
    conformance::sending(&*ben, ACCOUNT, &room).unwrap();
}

#[test]
fn two_people_talk_in_a_private_room() {
    let node = Fake::new();
    let (ann, ben, room) = two(&node);
    let shown = ben.room(&room);
    assert_eq!((shown.name.as_str(), shown.kind, shown.invites), ("Garden", Kind::Group, Invites::Link));
    assert!(shown.security.contains("Private") && shown.security.contains("encrypted"));

    let came = |person: &Person<Fake>, notice: &str| person.messages(&room).iter().any(|m| m.body == Body::Notice(notice.into()));
    wait_for("Ben's coming", || (came(&ann, "Ben joined the room") && came(&ben, "You joined the room")).then_some(()));

    let key = ann.say(&room, "Who has seeds?");
    ann.sent(&room, &key, Sent::Accepted);
    let question = ben.sees(&room, "Who has seeds?");
    assert_eq!(question.sender.name.as_deref(), Some("Ann"));
    let reply = ben.answer(&room, "I do", Some(&question.key));
    let seen = ann.sees(&room, "I do");
    let quote = seen.reply_to.unwrap();
    assert_eq!((quote.key.as_deref(), quote.preview.as_deref()), (Some(key.as_str()), Some("Who has seeds?")));
    assert_eq!((ann.room(&room).unread, ann.room(&room).mentions), (1, 1), "an answer to Ann is for her");

    ben.act(ACCOUNT, &room, Action::Edit { key: reply.clone(), text: "I do, tomatoes".into() }).unwrap();
    assert!(ann.sees(&room, "I do, tomatoes").edited);
    ben.act(ACCOUNT, &room, Action::React { key: question.key.clone(), emoji: "🌱".into(), on: true }).unwrap();
    wait_for("the reaction", || {
        ann.message(&room, &key).reactions.first().filter(|r| (r.emoji.as_str(), r.count, r.mine) == ("🌱", 1, false)).map(drop)
    });
    ben.act(ACCOUNT, &room, Action::Delete { key: reply }).unwrap();
    wait_for("the deletion", || (ann.message(&room, &seen.key).body == Body::Deleted).then_some(()));
    assert_eq!(ann.room(&room).unread, 0, "there is nothing left to read");
    assert_eq!(ann.members(ACCOUNT, &room).unwrap().len(), 2);
}

#[test]
fn what_is_read_stays_read() {
    let node = Fake::new();
    let (mut ann, ben, room) = two(&node);
    ben.say(&room, "one");
    ben.say(&room, "two");
    ann.sees(&room, "two");
    assert_eq!(ann.room(&room).unread, 2);
    let one = ann.sees(&room, "one").key;
    ann.act(ACCOUNT, &room, Action::MarkRead { key: one.clone() }).unwrap();
    assert_eq!(ann.room(&room).unread, 1);
    ann.stop();
    ben.say(&room, "three");
    ann.start();
    ann.sees(&room, "three");
    assert_eq!(ann.room(&room).unread, 2);
    assert_eq!(ann.window(ACCOUNT, &room, None, 50).unwrap().read_to, Some(one));
}

#[test]
fn history_from_before_joining_is_not_news() {
    let node = Fake::new();
    let ann = Person::new(&node, "Ann");
    ann.online();
    let room = ann.create_group(ACCOUNT, "Garden").unwrap();
    let key = ann.say(&room, "long ago");
    ann.sent(&room, &key, Sent::Accepted);
    let ben = Person::new(&node, "Ben");
    ben.join(&ann.link(&room)).unwrap();
    ben.sees(&room, "long ago");
    assert_eq!(ben.room(&room).unread, 0);
}

#[test]
fn a_message_waits_for_the_node_under_one_key() {
    let node = Fake::new();
    let (mut ann, ben, room) = two(&node);
    node.set(|w| w.down = true);
    wait_for("offline", || matches!(ann.accounts().unwrap()[0].state, AccountState::Offline(_)).then_some(()));
    let first = ann.say(&room, "written offline");
    let edited = ann.say(&room, "tpyo");
    ann.act(ACCOUNT, &room, Action::Edit { key: edited.clone(), text: "typo".into() }).unwrap();
    assert_eq!(ann.message(&room, &first).sent, Some(Sent::Queued));
    // Neither the message nor its key may depend on the adapter staying up.
    ann.stop();
    ann.start();
    assert_eq!(ann.message(&room, &first).sent, Some(Sent::Queued));
    node.set(|w| w.down = false);
    ann.sent(&room, &first, Sent::Accepted);
    ann.sent(&room, &edited, Sent::Accepted);
    ben.sees(&room, "typo");
    assert_eq!(ben.texts(&room), ["written offline", "typo"]);
}

#[test]
fn what_others_wrote_meanwhile_comes_before_what_waited() {
    let node = Fake::new();
    let (mut ann, ben, room) = two(&node);
    node.set(|w| w.down = true);
    let mine = ann.say(&room, "waited");
    let answer = ann.answer(&room, "answered myself", Some(&mine));
    ann.stop();
    node.set(|w| w.down = false);
    ben.say(&room, "meanwhile");
    let key = ben.say(&room, "and more");
    ben.sent(&room, &key, Sent::Accepted);
    ann.start();
    ann.sent(&room, &answer, Sent::Accepted);
    assert_eq!(ann.texts(&room), ["meanwhile", "and more", "waited", "answered myself"]);
    let seen = ben.sees(&room, "answered myself");
    assert_eq!(seen.reply_to.unwrap().preview.as_deref(), Some("waited"));
    assert_eq!(ben.texts(&room), ann.texts(&room));
}

#[test]
fn a_dropped_message_fails_and_can_be_sent_again() {
    let node = Fake::new();
    let (ann, ben, room) = two(&node);
    node.set(|w| w.drops = true);
    let key = ann.say(&room, "lost");
    ann.sent(&room, &key, Sent::Failed { retry: true });
    assert_eq!(ann.message(&room, &key).can, []);
    node.set(|w| w.drops = false);
    ann.act(ACCOUNT, &room, Action::Retry { key: key.clone() }).unwrap();
    ann.sent(&room, &key, Sent::Accepted);
    ben.sees(&room, "lost");
    assert_eq!((ann.texts(&room), ben.texts(&room)), (vec!["lost".to_owned()], vec!["lost".to_owned()]));
}

#[test]
fn a_lost_answer_sends_nothing_twice() {
    let node = Fake::new();
    let (ann, ben, room) = two(&node);
    node.set(|w| w.breaks = 1);
    let key = ann.say(&room, "once");
    ann.sent(&room, &key, Sent::Accepted);
    ben.sees(&room, "once");
    ann.say(&room, "after");
    ben.sees(&room, "after");
    assert_eq!(ben.texts(&room), ["once", "after"]);
    assert_eq!(ann.texts(&room), ["once", "after"]);
}

#[test]
fn keeps_what_river_drops_and_comes_back_after_being_dropped() {
    let node = Fake::new();
    let square = Public::new(&node);
    let room = &square.id;
    let (mut ann, ben) = (Person::new(&node, "Ann"), Person::new(&node, "Ben"));
    ann.join(&square.link()).unwrap();
    ben.join(&square.link()).unwrap();
    assert!(ann.room(room).security.contains("Public"));
    let early = ben.say(room, "the first");
    ann.sees(room, "the first");
    noise(&node, &square, &GENERATION, 100);
    ben.sees(room, "noise 99");
    ann.sees(room, "noise 99");
    assert_eq!(names(&ann, room), ["Noise"]);
    assert_eq!(ben.texts(room).len(), 101);
    assert_eq!(ben.texts(room)[0], "the first");
    assert_eq!(ben.message(room, &early).can, [Can::Reply], "it can't be changed any more, but answered");
    let page = ben.window(ACCOUNT, room, Some(&ben.sees(room, "noise 0").key), 50).unwrap();
    assert_eq!(page.older, Older::Start);

    let back = ben.answer(room, "still here", Some(&early));
    ben.sent(room, &back, Sent::Accepted);
    let seen = ann.sees(room, "still here");
    assert_eq!(seen.sender.name.as_deref(), Some("Ben"));
    assert_eq!(seen.reply_to.unwrap().preview.as_deref(), Some("the first"));
    ann.stop();
    ann.start();
    assert_eq!(ann.texts(room).len(), 102, "and through a restart");

    let cat = Person::new(&node, "Cat");
    cat.join(&square.link()).unwrap();
    assert_eq!(cat.window(ACCOUNT, room, None, 200).unwrap().older, Older::Gone);
}

#[test]
fn what_is_deleted_as_river_drops_it_goes_from_the_archive_too() {
    let node = Fake::new();
    let square = Public::new(&node);
    let room = &square.id;
    let (ann, ben) = (Person::new(&node, "Ann"), Person::new(&node, "Ben"));
    ann.join(&square.link()).unwrap();
    ben.join(&square.link()).unwrap();
    let key = ben.say(room, "a slip");
    let slip = ann.sees(room, "a slip").key;
    noise(&node, &square, &GENERATION, 99);
    ben.sees(room, "noise 98");
    // The deletion is one message more than the room keeps, so what it deletes is gone when it arrives.
    ben.act(ACCOUNT, room, Action::Delete { key: key.clone() }).unwrap();
    wait_for("the deletion", || (ann.message(room, &slip).body == Body::Deleted).then_some(()));
    assert_eq!(ben.message(room, &key).body, Body::Deleted);
}

#[test]
fn somebody_who_dropped_out_can_still_invite() {
    let node = Fake::new();
    let square = Public::new(&node);
    let room = &square.id;
    let ben = Person::new(&node, "Ben");
    ben.join(&square.link()).unwrap();
    noise(&node, &square, &GENERATION, 100);
    ben.sees(room, "noise 99");
    assert_eq!(names(&ben, room), ["Noise"]);
    let cat = Person::new(&node, "Cat");
    cat.join(&ben.link(room)).unwrap();
    cat.joined(room);
    cat.say(room, "Ben let me in");
    ben.sees(room, "Ben let me in");
}

#[test]
fn an_invitation_from_before_a_new_key_waits_for_the_owner() {
    let node = Fake::new();
    let mut ann = Person::new(&node, "Ann");
    ann.online();
    let room = ann.create_group(ACCOUNT, "Garden").unwrap();
    let (first, second) = (ann.link(&room), ann.link(&room));
    let ben = Person::new(&node, "Ben");
    ben.join(&first).unwrap();
    // A new member gets a new key, which the second invitation lacks.
    wait_for("a new key", || (ann.members(ACCOUNT, &room).unwrap().len() == 2).then_some(()));
    ann.say(&room, "under the new key");
    ben.sees(&room, "under the new key");
    ann.stop();
    let cat = Person::new(&node, "Cat");
    cat.join(&second).unwrap();
    let ConversationState::ReadOnly(why) = cat.room(&room).state else { panic!("Cat can't have the key yet") };
    assert!(why.contains("key"), "{why}");
    assert!(cat.messages(&room).iter().any(|m| m.body == Body::Locked));
    let refused = cat.act(
        ACCOUNT,
        &room,
        Action::Send { text: "hi".into(), reply_to: None, request: "x".into(), run: conformance::run_of(&*cat, ACCOUNT), image: None },
    );
    assert_eq!(refused.unwrap_err().code, Code::NotPossible);
    ann.start();
    cat.joined(&room);
    cat.sees(&room, "under the new key");
    cat.say(&room, "hi");
    assert_eq!(ann.sees(&room, "hi").sender.name.as_deref(), Some("Cat"));
}

#[test]
fn an_invitation_lets_one_person_in() {
    let node = Fake::new();
    let ann = Person::new(&node, "Ann");
    ann.online();
    let room = ann.create_group(ACCOUNT, "Garden").unwrap();
    let link = ann.link(&room);
    let ben = Person::new(&node, "Ben");
    ben.join(&link).unwrap();
    ben.say(&room, "hello");
    assert_eq!(ben.join(&link).unwrap(), room, "Ben is in already");
    let cat = Person::new(&node, "Cat");
    let refused = cat.join(&link).unwrap_err();
    assert!(refused.message.contains("already used"), "{refused}");
    assert_eq!(cat.conversations(ACCOUNT).unwrap(), []);
    // The code alone is what riverctl gives.
    let code = ann.link(&room).split_once("invitation=").unwrap().1.to_owned();
    cat.join(&code).unwrap();
    cat.joined(&room);
}

#[test]
fn a_bad_invitation_is_not_repeated() {
    let node = Fake::new();
    let ann = Person::new(&node, "Ann");
    ann.online();
    let room = ann.create_group(ACCOUNT, "Garden").unwrap();
    let mut link = ann.link(&room);
    link.truncate(link.len() - 9);
    let refused = Person::new(&node, "Ben").join(&link).unwrap_err();
    assert_eq!(refused.code, Code::Invalid);
    let secret = link.split_once("invitation=").unwrap().1;
    assert!(!refused.message.contains(&secret[..12]), "{refused}");
}

#[test]
fn a_text_that_river_would_drop_is_refused() {
    let node = Fake::new();
    let ann = Person::new(&node, "Ann");
    ann.online();
    let room = ann.create_group(ACCOUNT, "Garden").unwrap();
    let long =
        Action::Send { text: "a".repeat(1000), reply_to: None, request: "x".into(), run: conformance::run_of(&*ann, ACCOUNT), image: None };
    let refused = ann.act(ACCOUNT, &room, long).unwrap_err();
    assert_eq!(refused.code, Code::Invalid);
    assert!(refused.message.contains("1000 bytes"), "{refused}");
    assert_eq!(ann.texts(&room), [""; 0]);
}

#[test]
fn a_new_name_reaches_the_others() {
    let node = Fake::new();
    let (ann, ben, room) = two(&node);
    ben.say(&room, "hello");
    ann.sees(&room, "hello");
    ben.set_nickname("Benjamin").unwrap();
    wait_for("the new name", || (ann.sees(&room, "hello").sender.name.as_deref() == Some("Benjamin")).then_some(()));
}

#[test]
fn leaving_removes_what_was_here() {
    let node = Fake::new();
    let (mut ann, ben, room) = two(&node);
    ben.say(&room, "secret");
    ann.sees(&room, "secret");
    ann.leave(ACCOUNT, &room).unwrap();
    assert_eq!(ann.conversations(ACCOUNT).unwrap(), []);
    ben.say(&room, "more");
    std::thread::sleep(Duration::from_millis(300));
    ann.stop();
    ann.start();
    assert_eq!(ann.conversations(ACCOUNT).unwrap(), []);
}

#[test]
fn files_are_encrypted() {
    let node = Fake::new();
    let mut ann = Person::new(&node, "Ann");
    ann.online();
    let room = ann.create_group(ACCOUNT, "Garden").unwrap();
    ann.say(&room, "plain words");
    ann.stop();
    for file in std::fs::read_dir(&ann.dir).unwrap() {
        let path = file.unwrap().path();
        let bytes = std::fs::read(&path).unwrap();
        for word in ["plain words", "SQLite format", &room] {
            assert!(!bytes.windows(word.len()).any(|w| w == word.as_bytes()), "{word} is in {path:?}");
        }
    }
}

#[test]
fn a_room_under_an_earlier_contract_moves() {
    let node = Fake::new();
    let (ann, mut ben, room) = two(&node);
    let key = ann.say(&room, "from before");
    ann.sent(&room, &key, Sent::Accepted);
    let link = ann.link(&room);
    ben.stop();
    drop(ann);
    // As if both had last used it under the contract before ours.
    let before = earlier().find(|g| **g != *GENERATION).unwrap();
    node.set(|w| {
        let held = w.rooms.remove(&place(&room, &GENERATION)).unwrap();
        w.rooms.insert(place(&room, before), held);
    });
    let cat = Person::new(&node, "Cat");
    cat.join(&link).unwrap();
    cat.joined(&room);
    cat.sees(&room, "from before");
    cat.say(&room, "from after");
    ben.start();
    ben.sees(&room, "from after");
    assert_eq!(node.world().rooms.len(), 2, "the old one is left as it is");
}

#[test]
fn what_was_said_under_the_earlier_contract_comes_along() {
    let node = Fake::new();
    let square = Public::new(&node);
    let before = earlier().next().unwrap();
    let cat = Person::new(&node, "Cat");
    cat.online();
    std::thread::sleep(Duration::from_millis(200));
    node.set(|w| {
        let held = w.rooms.remove(&place(&square.id, &GENERATION)).unwrap();
        w.rooms.insert(place(&square.id, before), held);
        // Cat finds the room, and no more: not under our contract, then under the one before.
        w.reads = Some(2);
    });
    std::thread::scope(|scope| {
        let joining = scope.spawn(|| cat.join(&square.link()).unwrap());
        wait_for("Cat to be cut off", || node.world().down.then_some(()));
        noise(&node, &square, before, 3);
        node.set(|w| (w.down, w.reads) = (false, None));
        joining.join().unwrap();
    });
    cat.sees(&square.id, "noise 2");
    let key = cat.say(&square.id, "hello");
    cat.sent(&square.id, &key, Sent::Accepted);
    let moved = node.world().rooms[&place(&square.id, &GENERATION)].1.clone();
    assert!(moved.recent_messages.messages.len() > 6, "it is there for the others too");
}

#[test]
fn stops_writing_once_river_has_moved_on() {
    let node = Fake::new();
    let (mut ann, ben, room) = two(&node);
    ann.stop();
    let author = ed25519_dalek::SigningKey::from_bytes(&AUTHOR);
    assert_eq!(bs58::encode(author.verifying_key().as_bytes()).into_string(), <Fake as Node>::AUTHOR);
    let app = b"river.room-contract";
    let floor = PointerFloor::never_resolved();
    let resolver = PointerResolver::new(&author.verifying_key(), app, floor).unwrap();
    let (version, code_hash) = (23, [5; 32]);
    let message = pointer_signing_message(resolver.pointer_params(), version, &code_hash);
    let signature = ed25519_dalek::Signer::sign(&author, &message).to_bytes();
    let record = PointerRecord { version, code_hash, signature }.encode().to_vec();
    node.set(|w| drop(w.other.insert(resolver.pointer_id(), record)));
    ann.start();
    let why = wait_for("the news", || match ann.room(&room).state {
        ConversationState::ReadOnly(why) => Some(why),
        _ => None,
    });
    assert!(why.contains("Update Hurdling Cats"), "{why}");
    assert!(ann.settings().outdated);
    let refused = ann.act(
        ACCOUNT,
        &room,
        Action::Send { text: "hi".into(), reply_to: None, request: "x".into(), run: conformance::run_of(&*ann, ACCOUNT), image: None },
    );
    assert_eq!(refused.unwrap_err().code, Code::NotPossible);
    assert_eq!(ann.create_group(ACCOUNT, "Another").unwrap_err().code, Code::NotPossible);
    // Reading goes on.
    ben.say(&room, "can you read this?");
    ann.sees(&room, "can you read this?");
}

#[test]
fn quiet_rooms_stay_quiet() {
    let node = Fake::new();
    let (ann, ben, room) = two(&node);
    let key = ben.say(&room, "hello");
    ben.sent(&room, &key, Sent::Accepted);
    ann.sees(&room, "hello");
    std::thread::sleep(Duration::from_millis(500));
    let before = node.world().updates;
    drop((ann.told(), ben.told()));
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(node.world().updates, before, "nothing is sent when nothing happens");
    assert_eq!((ann.told(), ben.told()), (vec![], vec![]));
}

#[test]
fn our_own_node_runs_only_when_it_is_needed() {
    let node = Fake::new();
    let mut ann = Person::new(&node, "Ann");
    assert!(!ann.needs_own_node(), "the person chose one");
    ann.set_node("").unwrap();
    assert!(!ann.needs_own_node(), "nobody uses Freenet yet");
    ann.hub_reads();
    assert!(ann.needs_own_node());

    let state = |ann: &Person<Fake>| ann.accounts().unwrap()[0].state.clone();
    let own = |peers| OwnNode { state: "running".into(), address: Some("127.0.0.1:41234".into()), peers: Some(peers), problem: None };
    assert_eq!(state(&ann), AccountState::Connecting);
    let why = Some("no gateway".to_string());
    ann.own_node(OwnNode { state: "starting".into(), problem: why, ..Default::default() });
    assert_eq!(state(&ann), AccountState::Offline("The Freenet node can't connect. no gateway".into()));
    // It answers, but there is nobody to talk to.
    ann.own_node(own(0));
    assert_eq!(state(&ann), AccountState::Connecting);
    ann.told();
    // Who makes a room meanwhile gets it as soon as there is.
    let room = std::thread::scope(|scope| {
        let making = scope.spawn(|| ann.create_group(ACCOUNT, "Seeds"));
        std::thread::sleep(Duration::from_millis(300));
        assert!(!making.is_finished());
        ann.own_node(own(1));
        making.join().unwrap().unwrap()
    });
    ann.online();
    assert!(ann.told().contains(&"accounts".into()));
    assert_eq!((ann.settings().node.as_str(), ann.settings().own_node), ("", Some(own(1))));
    let key = ann.say(&room, "hello");
    ann.sent(&room, &key, Sent::Accepted);

    // With a room it runs from the start, before the hub asks.
    ann.stop();
    ann.start();
    assert!(ann.needs_own_node());
    ann.set_node("7509").unwrap();
    assert!(!ann.needs_own_node());
    ann.online();
    assert_eq!((ann.settings().node.as_str(), ann.settings().own_node), ("127.0.0.1:7509", None));
}
