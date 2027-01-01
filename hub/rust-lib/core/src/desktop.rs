//! The person's desktop, over its session bus: notifications, the number on Basecamp's icon, and Basecamp's window.
//!
//! Basecamp offers apps none of these. What a notification says is up to the UI, which knows what the person wants shown.
//! Nothing of it may end up in a log or an error.

use crate::lock;
use hurdling_cats_interface::contract::{Code, Error, Result};
use hurdling_cats_interface::hub::Place;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use zbus::export::futures_core::Stream;
use zbus::{Connection, MatchRule, MessageStream, Variant, block_on, connection, message};

const SERVICE: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
/// What Basecamp calls its own window and desktop file. Desktops find its icon and its place in the dock by it.
const BASECAMP: &str = "logos-basecamp";
const PATIENCE: Duration = Duration::from_secs(5);

type Connect = Box<dyn Fn() -> zbus::Result<Connection> + Send + Sync>;
type Clicked = Box<dyn Fn(Place) + Send + Sync>;

/// A notification for each chat at most. They stay when this is dropped, as the desktop has them.
pub struct Desktop(Arc<Shared>);

struct Shared {
    connect: Connect,
    clicked: Clicked,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    bus: Option<Connection>,
    /// Whether the desktop takes the text of a notification for markup. `None` until it has said.
    markup: Option<bool>,
    /// The desktop's numbers for the notifications that are there.
    shown: BTreeMap<Place, u32>,
    count: u32,
}

impl Desktop {
    /// `clicked` hears of each click on a notification, on a thread of its own.
    pub fn new(clicked: Clicked) -> Self {
        Self::on(Box::new(|| block_on(connection::Builder::session().method_timeout(PATIENCE).build())), clicked)
    }

    /// As `new`, on another bus than the session's.
    pub fn on(connect: Connect, clicked: Clicked) -> Self {
        Desktop(Arc::new(Shared { connect, clicked, state: Mutex::default() }))
    }

    /// Shows this in place of what is shown for the chat. `NotPossible` where nothing shows notifications.
    pub fn notify(&self, place: &Place, title: &str, text: &str) -> Result<()> {
        let mut state = lock(&self.0.state);
        let bus = self.bus(&mut state)?;
        let markup = match state.markup {
            Some(markup) => markup,
            None => {
                let can = block_on(bus.call_method(Some(SERVICE), PATH, Some(SERVICE), "GetCapabilities", &()));
                let can: Vec<String> = can.and_then(|answer| answer.body().deserialize()).map_err(why)?;
                *state.markup.insert(can.iter().any(|c| c == "body-markup"))
            }
        };
        let text = if markup { escaped(text) } else { text.into() };
        let hints = HashMap::from([("desktop-entry", Variant::from(BASECAMP)), ("category", Variant::from("im.received"))]);
        let replaces = state.shown.get(place).copied().unwrap_or_default();
        let actions = ["default", "Open"].as_slice();
        let all = ("Hurdling Cats", replaces, BASECAMP, title, text.as_str(), actions, hints, -1i32);
        let answer = block_on(bus.call_method(Some(SERVICE), PATH, Some(SERVICE), "Notify", &all)).map_err(why)?;
        let id = answer.body().deserialize().map_err(why)?;
        state.shown.insert(place.clone(), id);
        Ok(())
    }

    /// Takes the chat's notification away, if it is still there.
    pub fn withdraw(&self, place: &Place) -> Result<()> {
        let mut state = lock(&self.0.state);
        let Some(id) = state.shown.remove(place) else { return Ok(()) };
        let bus = self.bus(&mut state)?;
        // It answers with an error if the person was quicker.
        let _ = block_on(bus.call_method(Some(SERVICE), PATH, Some(SERVICE), "CloseNotification", &id));
        Ok(())
    }

    /// Takes all away, and the number on the icon.
    pub fn clear(&self) -> Result<()> {
        let places: Vec<_> = lock(&self.0.state).shown.keys().cloned().collect();
        places.iter().try_for_each(|place| self.withdraw(place))?;
        self.set_count(0)
    }

    /// The number on Basecamp's icon, where the desktop has such. It goes with our connection, so when Basecamp quits.
    pub fn set_count(&self, count: u32) -> Result<()> {
        let mut state = lock(&self.0.state);
        if state.count == count {
            return Ok(());
        }
        let bus = self.bus(&mut state)?;
        let look = HashMap::from([("count", Variant::from(i64::from(count))), ("count-visible", Variant::from(count > 0))]);
        let all = (format!("application://{BASECAMP}.desktop"), look);
        let path = "/com/canonical/unity/launcherentry/hurdling_cats";
        block_on(bus.emit_signal(None::<&str>, path, "com.canonical.Unity.LauncherEntry", "Update", &all)).map_err(why)?;
        state.count = count;
        Ok(())
    }

    fn bus(&self, state: &mut State) -> Result<Connection> {
        if let Some(bus) = state.bus.as_ref().filter(|bus| !bus.is_closed()) {
            return Ok(bus.clone());
        }
        *state = State::default();
        let bus = (self.0.connect)().map_err(why)?;
        let signals = || MatchRule::builder().msg_type(message::Type::Signal);
        let news = signals().interface(SERVICE).path(PATH).build();
        // Another program that shows them counts anew, and may take text differently.
        let owner = signals().interface("org.freedesktop.DBus").member("NameOwnerChanged").arg(0, SERVICE).build();
        for rule in [news, owner] {
            let signals = block_on(MessageStream::for_match_rule(rule.map_err(why)?, &bus, None)).map_err(why)?;
            let shared = self.0.clone();
            std::thread::spawn(move || shared.listen(signals));
        }
        state.bus = Some(bus.clone());
        Ok(bus)
    }
}

impl Shared {
    /// Never waits for the state inside `block_on`: whoever has it may need this thread to read the bus.
    fn listen(&self, mut signals: MessageStream) {
        while let Some(signal) = block_on(std::future::poll_fn(|cx| Pin::new(&mut signals).poll_next(cx))) {
            let Ok(signal) = signal else { continue };
            let header = signal.header();
            let Some(member) = header.member() else { continue };
            let body = signal.body();
            match member.as_str() {
                "ActionInvoked" => {
                    let Ok((id, _)) = body.deserialize::<(u32, &str)>() else { continue };
                    if let Some(place) = lock(&self.state).place(id) {
                        (self.clicked)(place);
                    }
                }
                "NotificationClosed" => {
                    let Ok((id, _)) = body.deserialize::<(u32, u32)>() else { continue };
                    lock(&self.state).shown.retain(|_, shown| *shown != id);
                }
                "NameOwnerChanged" => {
                    let mut state = lock(&self.state);
                    state.shown.clear();
                    state.markup = None;
                }
                _ => {}
            }
        }
    }
}

impl State {
    fn place(&self, id: u32) -> Option<Place> {
        self.shown.iter().find(|(_, shown)| **shown == id).map(|(place, _)| place.clone())
    }
}

/// zbus's errors can hold the message that was sent.
fn why(e: zbus::Error) -> Error {
    match e {
        zbus::Error::InputOutput(e) if e.kind() == std::io::ErrorKind::TimedOut => {
            Error::new(Code::Unavailable, "The desktop's notifications don't answer.")
        }
        _ => Error::new(Code::NotPossible, "This desktop shows no notifications."),
    }
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Brings Basecamp's window to the front, also out of the tray, by what a second start of Basecamp does: it connects to
/// the socket of the one that runs, named after its user directory. That holds `inside`, a directory of a module.
pub fn bring_forward(inside: &Path) {
    let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR") else { return };
    for dir in inside.ancestors() {
        let digest = Sha256::digest(dir.as_os_str().as_encoded_bytes());
        let name: String = digest.iter().take(16).map(|b| format!("{b:02x}")).collect();
        if UnixStream::connect(Path::new(&runtime).join(format!("logos-basecamp-{name}"))).is_ok() {
            return;
        }
    }
}
