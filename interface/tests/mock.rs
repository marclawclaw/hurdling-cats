//! What the mock does beyond the contract: its seeds, events and controls.

use hurdling_cats_interface::contract::*;
use hurdling_cats_interface::mock::{ACCOUNT, Config, Event, Mock};
use hurdling_cats_interface::{Body, Message, Sent};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn all(mock: &Mock, conversation: &str) -> Vec<Message> {
    mock.window(ACCOUNT, conversation, None, MAX_WINDOW).unwrap().messages
}

fn send(mock: &Mock, request: &str) -> String {
    let action = Action::Send {
        text: "hi".into(),
        reply_to: None,
        request: request.into(),
        run: mock.accounts().unwrap()[0].run.clone(),
        image: None,
    };
    mock.act(ACCOUNT, "direct", action).unwrap().unwrap()
}

fn sent(mock: &Mock, key: &str) -> Option<Sent> {
    all(mock, "direct").into_iter().find(|m| m.key == key).unwrap().sent
}

#[test]
fn seeds_cover_every_body_and_send_state() {
    let mock = Mock::default();
    let bodies: std::collections::HashSet<_> = all(&mock, "group").iter().map(|m| std::mem::discriminant(&m.body)).collect();
    assert_eq!(bodies.len(), 6);
    let states: Vec<_> = all(&mock, "direct").into_iter().filter_map(|m| m.sent).collect();
    for state in
        [Sent::Queued, Sent::HandedOff, Sent::Accepted, Sent::Delivered, Sent::Failed { retry: true }, Sent::Failed { retry: false }]
    {
        assert!(states.contains(&state), "{state:?}");
    }
}

#[test]
fn a_failed_send_can_be_retried() {
    let mock = Mock::default();
    mock.fail_next_send(true);
    let key = send(&mock, "1");
    assert_eq!(sent(&mock, &key), Some(Sent::Failed { retry: true }));
    mock.act(ACCOUNT, "direct", Action::Retry { key: key.clone() }).unwrap();
    assert_eq!(sent(&mock, &key), Some(Sent::Accepted));
}

#[test]
fn reordered_messages_arrive_newest_first_and_settle_in_order() {
    let mock = Mock::default();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let events = seen.clone();
    mock.on_event(move |e| events.lock().unwrap().push(e.clone()));
    let before = all(&mock, "direct").len();
    mock.reorder(2);
    let first = mock.receive(ACCOUNT, "direct", "@alice:mock", "one").unwrap();
    assert_eq!(all(&mock, "direct").len(), before);
    assert!(seen.lock().unwrap().is_empty());
    let second = mock.receive(ACCOUNT, "direct", "@alice:mock", "two").unwrap();
    let keys: Vec<_> = all(&mock, "direct").into_iter().map(|m| m.key).collect();
    assert_eq!(keys[before..], [first, second]);
    let changed = Event::Changed { account: ACCOUNT.into(), conversation: "direct".into() };
    assert!(seen.lock().unwrap().contains(&changed));
}

#[test]
fn configure_and_delay() {
    let mock = Mock::default();
    mock.configure(Config { protocol: "Other".into(), address: "@you:other".into(), ..Config::default() });
    assert_eq!(mock.info().unwrap().protocol, "Other");
    let ours = all(&mock, "direct").into_iter().find(|m| m.sender.me).unwrap();
    assert_eq!(ours.sender.address, "@you:other");
    mock.delay(Duration::from_millis(50));
    let start = Instant::now();
    mock.info().unwrap();
    assert!(start.elapsed() >= Duration::from_millis(50));
}

#[test]
fn invites_open_and_leave() {
    let mock = Mock::default();
    mock.accept_invite(ACCOUNT, "invite").unwrap();
    assert_eq!(mock.accept_invite(ACCOUNT, "invite").unwrap_err().code, Code::NotPossible);
    assert_eq!(mock.open_chat(ACCOUNT, "@alice:mock").unwrap(), "direct");
    assert_eq!(mock.open_chat(ACCOUNT, "nonsense").unwrap_err().code, Code::Invalid);
    let room = mock.open_chat(ACCOUNT, "#new").unwrap();
    assert!(mock.conversations(ACCOUNT).unwrap().iter().any(|c| c.id == room));
    mock.leave(ACCOUNT, &room).unwrap();
    assert_eq!(mock.window(ACCOUNT, &room, None, 1).unwrap_err().code, Code::NotFound);
    assert!(matches!(all(&mock, "archive")[0].body, Body::Text { .. }));
}

#[test]
fn an_invite_does_not_move_when_something_else_happens() {
    let mock = Mock::new(Config::default());
    let account = mock.accounts().unwrap()[0].id.clone();
    let invite = || {
        let all = mock.conversations(&account).unwrap();
        all.into_iter().find(|c| c.state == ConversationState::Invited).unwrap().activity_ms
    };
    let before = invite();
    mock.receive(&account, "direct", "@alice:mock", "hi").unwrap();
    assert_eq!(invite(), before);
}

#[test]
fn threads_count_apart_and_marks_can_be_set() {
    let mock = Mock::default();
    let general = || mock.conversations(ACCOUNT).unwrap().into_iter().find(|c| c.id == "general").unwrap();
    assert_eq!((general().unread, general().mentions, general().unread_threads), (1, 1, 1));
    let thread = all(&mock, "general")[0].thread.clone().unwrap();
    assert_eq!((thread.count, thread.unread), (2, 1));

    let events = Arc::new(Mutex::new(Vec::new()));
    let heard = events.clone();
    mock.on_event(move |e| heard.lock().unwrap().push(e.clone()));
    let last = all(&mock, &thread.conversation).pop().unwrap().key;
    mock.act(ACCOUNT, &thread.conversation, Action::MarkRead { key: last }).unwrap();
    assert_eq!((general().unread, general().mentions, general().unread_threads), (1, 0, 0));
    for conversation in [thread.conversation, "general".into()] {
        assert!(events.lock().unwrap().contains(&Event::Changed { account: ACCOUNT.into(), conversation }));
    }

    mock.act(ACCOUNT, "general", Action::MarkUnread { on: true }).unwrap();
    assert!(general().marked_unread);
    let last = all(&mock, "general").pop().unwrap().key;
    mock.act(ACCOUNT, "general", Action::MarkRead { key: last }).unwrap();
    assert!(!general().marked_unread && general().unread == 0);
}

#[test]
fn people_can_be_invited_to_a_group_later() {
    let mock = Mock::default();
    let [one, two] = [(); 2].map(|_| mock.create_group(ACCOUNT, " Vet visits ").unwrap());
    assert_ne!(one, two);
    let members = || mock.members(ACCOUNT, &one).unwrap().into_iter().map(|m| m.address).collect::<Vec<_>>();
    let invite = |address: &str| mock.invite(ACCOUNT, &one, &[address.into()]);
    invite("@carol:mock").unwrap();
    invite("@carol:mock").unwrap();
    invite("@dave:mock").unwrap();
    assert_eq!(members(), ["@me:mock", "@carol:mock", "@dave:mock"]);
    assert_eq!(invite("@me:mock").unwrap_err().code, Code::Invalid);
    assert_eq!(mock.members(ACCOUNT, &two).unwrap().len(), 1);
    let group = mock.conversations(ACCOUNT).unwrap().into_iter().find(|c| c.id == one).unwrap();
    assert_eq!((group.name.as_str(), group.kind), ("Vet visits", Kind::Group));
}
