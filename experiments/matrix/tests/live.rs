//! Two accounts on a real homeserver, given by HOMESERVER, with users alice and bob (password "pw").
#![recursion_limit = "256"]

use hurdling_cats_interface::{Body, Sent, check, text_ui};
use std::{path::PathBuf, sync::{Arc, atomic::{AtomicUsize, Ordering}}, time::Duration};
use try_matrix::session::Session;

fn until<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    for _ in 0..150 {
        if let Some(t) = f() {
            return t;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    panic!("timed out waiting for {what}");
}

#[test]
#[ignore = "needs HOMESERVER"]
fn an_encrypted_chat_survives_a_restart() {
    let server = std::env::var("HOMESERVER").unwrap();
    let dir = |n: &str| {
        let d = PathBuf::from(std::env::var("LIVE_DIR").unwrap()).join(n);
        std::fs::create_dir_all(&d).unwrap();
        d
    };
    let changes = Arc::new(AtomicUsize::new(0));
    let count = changes.clone();
    let mut alice = Session::login(&dir("alice"), &server, "alice", "pw", Arc::new(|_| {})).unwrap();
    let mut bob = Session::login(&dir("bob"), &server, "bob", "pw", Arc::new(move |_| { count.fetch_add(1, Ordering::SeqCst); })).unwrap();
    until("both online", || (alice.status().ends_with("Running") && bob.status().ends_with("Running")).then_some(()));
    let bob_id = bob.status().split(' ').next().unwrap().to_string();

    let chat = alice.open_chat(&bob_id).unwrap();
    until("the invite", || {
        let all = bob.conversations();
        if std::env::var("LIVE_DEBUG").is_ok() {
            eprintln!("bob: {} sees {:?}", bob.status(), all.iter().map(|c| (&c.id, c.invited)).collect::<Vec<_>>());
        }
        all.into_iter().find(|c| c.id == chat && c.invited)
    });
    bob.accept_invite(&chat).unwrap();
    until("bob joined, encrypted", || bob.conversations().into_iter().find(|c| c.id == chat && !c.invited && c.encrypted));
    bob.window(&chat).unwrap();

    let has = |s: &mut Session, text: &str| {
        let w = s.window(&chat).unwrap();
        check::window(&w).unwrap();
        w.messages.iter().any(|m| m.body == Body::text(text)).then_some(w)
    };
    alice.send(&chat, "hello bob").unwrap();
    until("the message", || has(&mut bob, "hello bob"));
    assert!(changes.load(Ordering::SeqCst) > 0, "bob was never told of a change");
    bob.send(&chat, "hello alice").unwrap();
    until("the answer", || has(&mut alice, "hello alice"));
    until("bob's to be accepted", || bob.window(&chat).unwrap().messages.iter()
        .any(|m| m.sent == Some(Sent::Accepted)).then_some(()));

    drop(bob);
    let mut bob = Session::restore(&dir("bob"), Arc::new(|_| {})).unwrap().expect("a saved session");
    alice.send(&chat, "still there?").unwrap();
    let w = until("a message after the restart", || has(&mut bob, "still there?"));
    println!("{}", text_ui::render(&w));
    until("history from before it", || has(&mut bob, "hello bob"));
}
