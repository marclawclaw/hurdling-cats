//! Against a stand-in for the desktop's service, which talks D-Bus with us directly.

use hurdling_cats_hub::Desktop;
use hurdling_cats_interface::contract::Code;
use hurdling_cats_interface::hub::Place;
use std::collections::HashMap;
use std::os::unix::net::UnixStream;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use zbus::export::futures_core::Stream;
use zbus::{Connection, Guid, MessageStream, OwnedVariant, block_on, connection};

const PATH: &str = "/org/freedesktop/Notifications";
const SERVICE: &str = "org.freedesktop.Notifications";

#[derive(Debug, PartialEq)]
enum Asked {
    Notify { replaces: u32, title: String, text: String, actions: Vec<String>, entry: String },
    Close(u32),
}

struct Service {
    asked: Sender<Asked>,
    markup: bool,
    next: u32,
}

#[zbus::interface(name = "org.freedesktop.Notifications")]
impl Service {
    fn get_capabilities(&self) -> Vec<String> {
        let all = ["actions", "body", "body-markup"];
        all[..if self.markup { 3 } else { 2 }].iter().map(|c| c.to_string()).collect()
    }

    #[allow(clippy::too_many_arguments)]
    fn notify(
        &mut self,
        _app: String,
        replaces: u32,
        _icon: String,
        title: String,
        text: String,
        actions: Vec<String>,
        hints: HashMap<String, OwnedVariant>,
        _expires: i32,
    ) -> u32 {
        let entry = hints["desktop-entry"].downcast_ref::<&str>().unwrap().to_owned();
        self.asked.send(Asked::Notify { replaces, title, text, actions, entry }).unwrap();
        self.next += 1;
        if replaces == 0 { self.next } else { replaces }
    }

    fn close_notification(&self, id: u32) {
        self.asked.send(Asked::Close(id)).unwrap();
    }
}

struct World {
    desktop: Desktop,
    asked: Receiver<Asked>,
    clicked: Receiver<Place>,
    /// The service's end of each connection made.
    ends: Arc<Mutex<Vec<Connection>>>,
}

fn world(markup: bool) -> World {
    let (ask, asked) = channel();
    let (click, clicked) = channel();
    let ends = Arc::new(Mutex::new(Vec::new()));
    let kept = ends.clone();
    let connect = move || {
        let (ours, theirs) = UnixStream::pair()?;
        let service = Service { asked: ask.clone(), markup, next: 6 };
        let server = std::thread::spawn(move || {
            let server = connection::Builder::unix_stream(theirs).server(Guid::generate()).p2p();
            block_on(server.serve_at(PATH, service).build())
        });
        let ours = block_on(connection::Builder::unix_stream(ours).p2p().method_timeout(Duration::from_secs(5)).build())?;
        kept.lock().unwrap().push(server.join().unwrap()?);
        Ok(ours)
    };
    let desktop = Desktop::on(Box::new(connect), Box::new(move |place| click.send(place).unwrap()));
    World { desktop, asked, clicked, ends }
}

impl World {
    fn next(&self) -> Asked {
        self.asked.recv_timeout(Duration::from_secs(5)).expect("nothing was asked of the desktop")
    }

    fn signal(&self, name: &str, body: &(impl serde::Serialize + zbus::DynamicType)) {
        self.signal_from(PATH, SERVICE, name, body);
    }

    fn signal_from(&self, path: &str, interface: &str, name: &str, body: &(impl serde::Serialize + zbus::DynamicType)) {
        let end = self.ends.lock().unwrap().last().unwrap().clone();
        block_on(end.emit_signal(None::<&str>, path, interface, name, body)).unwrap();
    }
}

fn place(conversation: &str) -> Place {
    Place { module: "m".into(), account: "a".into(), conversation: conversation.into() }
}

fn shown(replaces: u32, title: &str, text: &str) -> Asked {
    let actions = vec!["default".into(), "Open".into()];
    Asked::Notify { replaces, title: title.into(), text: text.into(), actions, entry: "logos-basecamp".into() }
}

#[test]
fn a_chat_has_one_notification() {
    let w = world(false);
    w.desktop.notify(&place("x"), "Alice", "New message").unwrap();
    assert_eq!(w.next(), shown(0, "Alice", "New message"));
    w.desktop.notify(&place("y"), "Bob", "New message").unwrap();
    assert_eq!(w.next(), shown(0, "Bob", "New message"));
    w.desktop.notify(&place("x"), "Alice", "2 new messages").unwrap();
    assert_eq!(w.next(), shown(7, "Alice", "2 new messages"));
    w.desktop.withdraw(&place("x")).unwrap();
    assert_eq!(w.next(), Asked::Close(7));
    // It is gone, and there is none to take away or replace.
    w.desktop.withdraw(&place("x")).unwrap();
    w.desktop.notify(&place("x"), "Alice", "New message").unwrap();
    assert_eq!(w.next(), shown(0, "Alice", "New message"));
}

#[test]
fn a_click_says_which_chat() {
    let w = world(false);
    w.desktop.notify(&place("x"), "Alice", "").unwrap();
    w.desktop.notify(&place("y"), "Bob", "").unwrap();
    w.signal("ActionInvoked", &(99u32, "default"));
    w.signal("ActionInvoked", &(8u32, "default"));
    w.signal("NotificationClosed", &(8u32, 2u32));
    assert_eq!(w.clicked.recv_timeout(Duration::from_secs(5)).unwrap(), place("y"));
    w.signal("ActionInvoked", &(8u32, "default"));
    w.signal("ActionInvoked", &(7u32, "default"));
    assert_eq!(w.clicked.recv_timeout(Duration::from_secs(5)).unwrap(), place("x"), "one that was closed still counts");
}

#[test]
fn text_is_never_markup() {
    for (markup, text) in [(true, "&lt;b&gt;a &amp; b"), (false, "<b>a & b")] {
        let w = world(markup);
        w.desktop.notify(&place("x"), "<i>", "<b>a & b").unwrap();
        assert_eq!(w.next(), shown(0, "<i>", text));
    }
}

#[test]
fn the_count_is_told_when_it_changes() {
    let w = world(false);
    w.desktop.set_count(0).unwrap();
    assert!(w.ends.lock().unwrap().is_empty(), "connects for nothing");
    w.desktop.notify(&place("x"), "", "").unwrap();
    let mut told = MessageStream::from(w.ends.lock().unwrap().last().unwrap());
    for count in [3, 3, 0] {
        w.desktop.set_count(count).unwrap();
    }
    for count in [3, 0] {
        let (app, look) = loop {
            let next = block_on(std::future::poll_fn(|cx| std::pin::Pin::new(&mut told).poll_next(cx))).unwrap().unwrap();
            if next.header().member().is_some_and(|m| m == "Update") {
                break next.body().deserialize::<(String, HashMap<String, OwnedVariant>)>().unwrap();
            }
        };
        assert_eq!(app, "application://logos-basecamp.desktop");
        assert_eq!(look["count"].downcast_ref::<i64>().unwrap(), count);
        assert_eq!(look["count-visible"].downcast_ref::<bool>().unwrap(), count > 0);
    }
}

#[test]
fn a_desktop_that_restarts_is_found_again() {
    let w = world(false);
    w.desktop.notify(&place("x"), "Alice", "one").unwrap();
    w.next();
    let end = w.ends.lock().unwrap().pop().unwrap();
    block_on(end.close()).unwrap();
    let again = (0..50).any(|_| {
        std::thread::sleep(Duration::from_millis(20));
        w.desktop.notify(&place("x"), "Alice", "two").is_ok()
    });
    assert!(again);
    assert_eq!(w.next(), shown(0, "Alice", "two"));
}

#[test]
fn another_program_that_shows_them_counts_anew() {
    let w = world(false);
    w.desktop.notify(&place("x"), "Alice", "one").unwrap();
    assert_eq!(w.next(), shown(0, "Alice", "one"));
    w.signal_from("/org/freedesktop/DBus", "org.freedesktop.DBus", "NameOwnerChanged", &(SERVICE, ":1.1", ":1.2"));
    std::thread::sleep(Duration::from_millis(200));
    w.desktop.withdraw(&place("x")).unwrap();
    w.desktop.notify(&place("x"), "Alice", "two").unwrap();
    assert_eq!(w.next(), shown(0, "Alice", "two"), "its number may be another app's now");
}

#[test]
fn all_can_be_taken_away() {
    let w = world(false);
    w.desktop.notify(&place("x"), "Alice", "").unwrap();
    w.desktop.notify(&place("y"), "Bob", "").unwrap();
    w.next();
    w.next();
    w.desktop.clear().unwrap();
    assert_eq!([w.next(), w.next()], [Asked::Close(7), Asked::Close(8)]);
}

#[test]
fn without_a_desktop_it_says_so() {
    let none = Desktop::on(Box::new(|| Err(zbus::Error::Unsupported)), Box::new(|_| {}));
    let error = none.notify(&place("x"), "Alice", "a secret").unwrap_err();
    assert_eq!(error.code, Code::NotPossible);
    assert!(!error.message.contains("secret"));
}
