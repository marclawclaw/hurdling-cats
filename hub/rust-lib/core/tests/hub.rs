use hurdling_cats_hub::{AdapterEvent, Connector, Event, Hub, Key, Keyring, Pace};
use hurdling_cats_interface::contract::*;
use hurdling_cats_interface::hub::*;
use hurdling_cats_interface::mock::{self, ACCOUNT, Config, Mock};
use hurdling_cats_interface::{Body, Message, Window};
use std::any::Any;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const A: &str = "a_module";
const B: &str = "b_module";

type Tell = Arc<dyn Fn(AdapterEvent) + Send + Sync>;

/// A module: a mock that can stop, and answer what no adapter should.
#[derive(Default)]
struct Module {
    mock: Mutex<Arc<Mock>>,
    down: Mutex<bool>,
    contract: Mutex<Option<String>>,
    oversized: Mutex<bool>,
    unreadable: Mutex<bool>,
    listeners: Mutex<Vec<(u32, Tell)>>,
}

impl Module {
    fn named(protocol: &str) -> Arc<Self> {
        let module = Arc::new(Module::default());
        module.load(protocol);
        module
    }

    /// A new process: nothing it held before is left.
    fn load(self: &Arc<Self>, protocol: &str) {
        let mock = Arc::new(Mock::new(Config { protocol: protocol.into(), ..Config::default() }));
        let me = Arc::downgrade(self);
        mock.on_event(move |e| {
            let event = match e.clone() {
                mock::Event::AccountsChanged => AdapterEvent::AccountsChanged,
                mock::Event::ConversationsChanged { account } => AdapterEvent::ConversationsChanged { account },
                mock::Event::Changed { account, conversation } => AdapterEvent::Changed { account, conversation },
            };
            if let Some(me) = me.upgrade() {
                me.tell(event);
            }
        });
        *self.mock.lock().unwrap() = mock;
        *self.down.lock().unwrap() = false;
        self.tell(AdapterEvent::Up);
    }

    fn crash(&self) {
        *self.down.lock().unwrap() = true;
        self.tell(AdapterEvent::Down);
    }

    fn tell(&self, event: AdapterEvent) {
        let listeners: Vec<_> = self.listeners.lock().unwrap().iter().map(|(_, t)| t.clone()).collect();
        listeners.iter().for_each(|t| t(event.clone()));
    }

    fn mock(&self) -> Result<Arc<Mock>> {
        if *self.down.lock().unwrap() {
            return Err(Error::new(Code::Unavailable, "down"));
        }
        if *self.unreadable.lock().unwrap() {
            return Err(read::<()>("<html>").unwrap_err());
        }
        Ok(self.mock.lock().unwrap().clone())
    }
}

impl Provider for Module {
    fn info(&self) -> Result<Info> {
        let mut info = self.mock()?.info()?;
        if let Some(contract) = self.contract.lock().unwrap().clone() {
            info.contract = contract;
        }
        Ok(info)
    }
    fn accounts(&self) -> Result<Vec<Account>> {
        self.mock()?.accounts()
    }
    fn conversations(&self, account: &str) -> Result<Vec<Conversation>> {
        self.mock()?.conversations(account)
    }
    fn spaces(&self, account: &str) -> Result<Vec<Space>> {
        self.mock()?.spaces(account)
    }
    fn threads(&self, account: &str, conversation: &str) -> Result<Vec<Message>> {
        self.mock()?.threads(account, conversation)
    }
    fn members(&self, account: &str, conversation: &str) -> Result<Vec<Member>> {
        self.mock()?.members(account, conversation)
    }
    fn window(&self, account: &str, conversation: &str, before: Option<&str>, limit: u32) -> Result<Window> {
        let more = if *self.oversized.lock().unwrap() { 1 } else { 0 };
        self.mock()?.window(account, conversation, before, limit + more)
    }
    fn image(&self, account: &str, conversation: &str, key: &str) -> Result<String> {
        self.mock()?.image(account, conversation, key)
    }
    fn act(&self, account: &str, conversation: &str, action: Action) -> Result<Option<String>> {
        self.mock()?.act(account, conversation, action)
    }
    fn open_chat(&self, account: &str, address: &str) -> Result<String> {
        self.mock()?.open_chat(account, address)
    }
    fn create_group(&self, account: &str, name: &str) -> Result<String> {
        self.mock()?.create_group(account, name)
    }
    fn invite(&self, account: &str, conversation: &str, addresses: &[String]) -> Result<()> {
        self.mock()?.invite(account, conversation, addresses)
    }
    fn invite_link(&self, account: &str, conversation: &str) -> Result<InviteLink> {
        self.mock()?.invite_link(account, conversation)
    }
    fn accept_invite(&self, account: &str, conversation: &str) -> Result<()> {
        self.mock()?.accept_invite(account, conversation)
    }
    fn leave(&self, account: &str, conversation: &str) -> Result<()> {
        self.mock()?.leave(account, conversation)
    }
    fn manage(&self, account: &str, conversation: &str, change: Change) -> Result<()> {
        self.mock()?.manage(account, conversation, change)
    }
}

#[derive(Clone, Default)]
struct Modules(BTreeMap<String, Arc<Module>>);

struct Listening(Arc<Module>, u32);

impl Drop for Listening {
    fn drop(&mut self) {
        self.0.listeners.lock().unwrap().retain(|(id, _)| *id != self.1);
    }
}

fn number() -> u32 {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

impl Connector for Modules {
    fn provider(&self, module: &str) -> Arc<dyn Provider> {
        self.0.get(module).cloned().unwrap_or_else(|| Arc::new(Module { down: Mutex::new(true), ..Module::default() }))
    }
    fn subscribe(&self, module: &str, tell: Tell) -> Box<dyn Any + Send> {
        let Some(module) = self.0.get(module) else { return Box::new(()) };
        if !*module.down.lock().unwrap() {
            tell(AdapterEvent::Up);
        }
        let id = number();
        module.listeners.lock().unwrap().push((id, tell));
        Box::new(Listening(module.clone(), id))
    }
}

/// So that no test asks the keyring of whoever runs it.
struct NoKeyring;

impl Keyring for NoKeyring {
    fn keep(&self, _: &str, _: &Key) -> std::result::Result<bool, String> {
        Ok(false)
    }
    fn find(&self, _: &str) -> std::result::Result<Option<Vec<u8>>, String> {
        Err("none here".into())
    }
}

struct Setup {
    a: Arc<Module>,
    b: Arc<Module>,
    dir: PathBuf,
    events: Arc<Mutex<Vec<Event>>>,
    hub: Option<Hub>,
}

impl Setup {
    /// Two adapters, neither connected.
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("hub-test-{}-{}", std::process::id(), number()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = Setup { a: Module::named("Aa"), b: Module::named("Bb"), dir, events: Arc::default(), hub: None };
        s.restart();
        s
    }

    fn connected() -> Self {
        let s = Setup::new();
        s.hub().connect_adapter(A).unwrap();
        s.hub().connect_adapter(B).unwrap();
        eventually("listening", || [&s.a, &s.b].iter().all(|m| m.listeners.lock().unwrap().len() == 1));
        s
    }

    fn restart(&mut self) {
        self.hub = None;
        let modules = Modules([(A.to_owned(), self.a.clone()), (B.to_owned(), self.b.clone())].into());
        let events = self.events.clone();
        let pace = Pace { retry: Duration::from_millis(50), check: Duration::from_millis(300) };
        let emit = Box::new(move |e| events.lock().unwrap().push(e));
        self.hub = Some(Hub::start(&self.dir, Box::new(modules), Box::new(NoKeyring), pace, emit));
    }

    fn hub(&self) -> &Hub {
        self.hub.as_ref().unwrap()
    }

    fn state(&self, module: &str) -> AdapterState {
        self.hub().adapters().into_iter().find(|a| a.module == module).unwrap().state
    }

    fn listed(&self, module: &str) -> usize {
        self.hub().conversations().iter().filter(|l| l.place.module == module).count()
    }

    fn preview(&self, place: &Place) -> Option<String> {
        self.hub().conversations().into_iter().find(|l| l.place == *place)?.conversation.preview
    }

    fn heard(&self, event: &Event) -> bool {
        self.events.lock().unwrap().contains(event)
    }
}

impl Drop for Setup {
    fn drop(&mut self) {
        self.hub = None;
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn place(module: &str, conversation: &str) -> Place {
    Place { module: module.into(), account: ACCOUNT.into(), conversation: conversation.into() }
}

fn run_of(hub: &Hub, module: &str) -> String {
    let adapter = hub.adapters().into_iter().find(|a| a.module == module);
    adapter.and_then(|a| a.accounts.into_iter().next()).map(|a| a.run).unwrap_or_default()
}

fn send(s: &Setup, module: &str, text: &str) -> Action {
    Action::Send { text: text.into(), reply_to: None, request: number().to_string(), run: run_of(s.hub(), module), image: None }
}

#[track_caller]
fn eventually(what: &str, check: impl Fn() -> bool) {
    let start = Instant::now();
    while !check() {
        assert!(start.elapsed() < Duration::from_secs(5), "never: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn prompt<T>(f: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let answer = f();
    assert!(start.elapsed() < Duration::from_millis(200), "took {:?}", start.elapsed());
    answer
}

#[test]
fn installed_adapters_are_not_connected_by_themselves() {
    let s = Setup::new();
    assert_eq!(s.hub().adapters(), []);
    assert_eq!(s.hub().inspect_adapter(A).unwrap().protocol, "Aa");
    assert_eq!(s.hub().adapters(), []);
    assert_eq!(s.hub().window(&place(A, "direct"), None, 5).unwrap_err().code, Code::NotFound);
    assert_eq!(s.hub().connect_adapter("../a").unwrap_err().code, Code::Invalid);
    assert_eq!(s.hub().connect_adapter("missing").unwrap_err().code, Code::Unavailable);
    assert_eq!(s.hub().adapters(), []);
}

#[test]
fn merges_newest_first_and_routes_by_place() {
    let s = Setup::connected();
    let list = s.hub().conversations();
    assert_eq!((s.listed(A), s.listed(B)), (9, 9));
    assert!(list.windows(2).all(|w| w[0].conversation.activity_ms >= w[1].conversation.activity_ms));
    assert!(list.iter().all(|l| l.protocol == if l.place.module == A { "Aa" } else { "Bb" }));

    // Seeding runs each mock's clock ahead by a millisecond per message.
    std::thread::sleep(Duration::from_millis(600));
    for module in [A, B] {
        let place = place(module, "direct");
        std::thread::sleep(Duration::from_millis(2));
        let key = s.hub().act(&place, send(&s, module, module)).unwrap().unwrap();
        let window = s.hub().window(&place, None, 1).unwrap();
        assert_eq!((&window.messages[0].key, &window.messages[0].body), (&key, &Body::text(module)));
        assert!(!s.hub().members(&place).unwrap().is_empty());
        eventually("the sent message leads the list", || {
            let first = s.hub().conversations().remove(0);
            first.place == place && first.conversation.preview.as_deref() == Some(module)
        });
    }
}

#[test]
fn adapter_events_become_the_hubs() {
    let s = Setup::connected();
    s.events.lock().unwrap().clear();
    s.a.mock().unwrap().receive(ACCOUNT, "direct", "@alice:mock", "hi").unwrap();
    eventually("changed", || s.heard(&Event::Changed(place(A, "direct"))));
    eventually("the list", || s.heard(&Event::ConversationsChanged));
    assert_eq!(s.preview(&place(A, "direct")).as_deref(), Some("hi"));
    assert!(!s.heard(&Event::AdaptersChanged));

    s.a.mock().unwrap().configure(Config { address: "@new:mock".into(), protocol: "Aa".into(), ..Config::default() });
    eventually("accounts", || s.heard(&Event::AdaptersChanged));
    assert_eq!(s.hub().adapters()[0].accounts[0].address, "@new:mock");
}

#[test]
fn chats_are_opened_accepted_and_left() {
    let s = Setup::connected();
    let opened = s.hub().open_chat(A, ACCOUNT, "@carol:mock").unwrap();
    eventually("opened", || s.listed(A) == 10);
    s.hub().leave(&opened).unwrap();
    eventually("left", || s.listed(A) == 9);
    s.hub().accept_invite(&place(A, "invite")).unwrap();
    s.hub().act(&place(A, "invite"), send(&s, A, "thanks")).unwrap();
    assert_eq!(s.hub().open_chat(A, ACCOUNT, "nonsense").unwrap_err().code, Code::Invalid);
}

#[test]
fn groups_are_made_and_people_invited() {
    let s = Setup::connected();
    assert_eq!(s.hub().adapters()[0].accounts[0].new_groups, Invites::Addresses);
    let group = s.hub().create_group(B, ACCOUNT, "Vet visits").unwrap();
    assert_eq!((group.module.as_str(), group.account.as_str()), (B, ACCOUNT));
    eventually("listed", || {
        let listed = |l: &Listed| l.conversation.name == "Vet visits" && l.conversation.invites == Invites::Addresses;
        s.hub().conversations().iter().any(|l| l.place == group && listed(l))
    });
    assert_eq!(s.listed(A), 9);

    let invite = |addresses: &[&str]| s.hub().invite(&group, &addresses.iter().map(|a| a.to_string()).collect::<Vec<_>>());
    assert_eq!(invite(&["@carol:mock", "nonsense"]).unwrap_err().code, Code::Invalid);
    assert_eq!(invite(&[]).unwrap_err().code, Code::Invalid);
    assert_eq!(s.hub().members(&group).unwrap().len(), 1);
    invite(&["@carol:mock", "@dave:mock"]).unwrap();
    assert_eq!(s.hub().members(&group).unwrap().len(), 3);
    assert_eq!(s.hub().create_group("other", ACCOUNT, "x").unwrap_err().code, Code::NotFound);
}

#[test]
fn a_group_is_run_and_left_to_be_read() {
    let s = Setup::connected();
    let group = place(A, "group");
    let listed = || s.hub().conversations().into_iter().find(|l| l.place == group).map(|l| l.conversation);
    let admins = || s.hub().members(&group).unwrap().into_iter().filter(|m| m.role == Role::Admin).count();
    assert_eq!(admins(), 1);
    s.hub().manage(&group, Change::SetRole { address: "@bob:mock".into(), role: Role::Admin }).unwrap();
    assert_eq!(admins(), 2);
    s.hub().manage(&group, Change::SetInviters { who: Inviters::Admins }).unwrap();
    s.hub().manage(&group, Change::Rename { name: "Cat keepers".into() }).unwrap();
    eventually("the new rules", || listed().is_some_and(|c| c.name == "Cat keepers" && c.inviters == Some(Inviters::Admins)));
    let other = s.hub().conversations().into_iter().find(|l| l.place == place(B, "group")).unwrap();
    assert_eq!(other.conversation.name, "Cat herders");
    assert_eq!(s.hub().manage(&place(A, "street"), Change::Rename { name: "x".into() }).unwrap_err().code, Code::NotPossible);

    s.hub().leave(&group).unwrap();
    eventually("ended", || listed().is_some_and(|c| matches!(c.state, ConversationState::Ended(_))));
    assert!(!s.hub().window(&group, None, 5).unwrap().messages.is_empty());
    assert_eq!(s.hub().act(&group, send(&s, A, "still there?")).unwrap_err().code, Code::NotPossible);
    s.hub().leave(&group).unwrap();
    eventually("deleted", || listed().is_none());
}

#[test]
fn a_link_is_made_with_every_call() {
    let s = Setup::connected();
    let link = |at: &Place| s.hub().invite_link(at);
    let one = link(&place(A, "street")).unwrap();
    assert!(one.link.starts_with("https://") && !one.note.is_empty());
    assert_ne!(link(&place(A, "street")).unwrap().link, one.link);
    assert_eq!(link(&place(A, "direct")).unwrap_err().code, Code::NotPossible);
    assert_eq!(link(&place(A, "group")).unwrap_err().code, Code::NotPossible);
    assert_eq!(link(&place("other", "group")).unwrap_err().code, Code::NotFound);
}

#[test]
fn pinned_come_first_and_marks_survive_a_restart() {
    let mut s = Setup::connected();
    // A group: a direct chat shares its mark with others.
    let last = place(B, "archive");
    let mark = Mark { pinned: true, muted: true, name: Some("  Mum ".into()) };
    s.hub().set_mark(&last, mark).unwrap();
    s.restart();
    assert_eq!(s.hub().adapters().len(), 2);
    eventually("both are back", || s.hub().conversations().len() == 18);
    let first = s.hub().conversations().remove(0);
    assert_eq!((first.place, first.mark), (last.clone(), Mark { pinned: true, muted: true, name: Some("Mum".into()) }));

    s.hub().set_mark(&last, Mark::default()).unwrap();
    assert_ne!(s.hub().conversations()[0].place, last);
    assert_eq!(s.hub().set_mark(&place("other", "x"), Mark::default()).unwrap_err().code, Code::NotFound);
}

#[test]
fn nothing_people_wrote_is_saved() {
    let s = Setup::connected();
    s.hub().act(&place(A, "direct"), send(&s, A, "a secret")).unwrap();
    eventually("listed", || s.preview(&place(A, "direct")).as_deref() == Some("a secret"));
    s.hub().set_mark(&place(A, "group"), Mark { pinned: true, ..Mark::default() }).unwrap();
    s.hub().set_mark(&place(B, "direct"), Mark { pinned: true, ..Mark::default() }).unwrap();
    // Beside it is only what the UI keeps, encrypted: see tests/kept.rs.
    let known = ["hub.json", "kept", "kept.key", "kept.new", "kept.key.new"];
    let mut files = std::fs::read_dir(&s.dir).unwrap().map(|f| f.unwrap().file_name());
    assert!(files.all(|f| known.iter().any(|k| f == **k)));
    let saved = std::fs::read_to_string(s.dir.join("hub.json")).unwrap();
    for text in ["a secret", "Cat herders", "Lunch?", "Alice"] {
        assert!(!saved.contains(text), "{text} is in {saved}");
    }
    // Only who was marked: the address says whom the mark is for.
    assert_eq!(saved.matches("@alice:mock").count(), 1, "{saved}");
}

#[test]
fn nothing_of_a_temporary_account_is_saved() {
    let mut s = Setup::connected();
    s.b.mock().unwrap().configure(Config { temporary: true, marks_unread: false, ..Config::default() });
    s.b.tell(AdapterEvent::AccountsChanged);
    eventually("known", || s.hub().adapters().iter().any(|a| a.accounts.iter().any(|a| a.temporary)));
    for module in [A, B] {
        for conversation in ["direct", "group"] {
            s.hub().set_mark(&place(module, conversation), Mark { pinned: true, ..Mark::default() }).unwrap();
        }
        s.hub().act(&place(module, "archive"), Action::MarkUnread { on: true }).unwrap();
    }
    let marks = |s: &Setup, module: &str| -> Vec<bool> {
        let all = s.hub().conversations();
        let pinned = |id: &str| all.iter().find(|l| l.place == place(module, id)).unwrap().mark.pinned;
        ["direct", "group", "archive"].map(pinned).to_vec()
    };
    assert_eq!((marks(&s, A), marks(&s, B)), (vec![true, true, false], vec![true, true, false]));
    // Not once it stopped either, when nothing else tells what it was.
    s.b.crash();
    s.hub().set_mark(&place(A, "archive"), Mark { pinned: true, ..Mark::default() }).unwrap();
    s.restart();
    s.b.load("Two");
    eventually("both are back", || s.hub().conversations().len() == 18);
    assert_eq!((marks(&s, A), marks(&s, B)), (vec![true; 3], vec![false; 3]));
    let unread = |p: Place| s.hub().conversations().into_iter().find(|l| l.place == p).unwrap().conversation.marked_unread;
    assert!(!unread(place(B, "archive")));
}

#[test]
fn an_unreadable_file_is_set_aside() {
    let mut s = Setup::connected();
    s.hub = None;
    std::fs::write(s.dir.join("hub.json"), "{").unwrap();
    s.restart();
    assert_eq!(s.hub().adapters(), []);
    assert_eq!(std::fs::read(s.dir.join("hub.json.unreadable")).unwrap(), b"{");
}

#[test]
fn another_version_is_refused_and_shown_when_it_comes_later() {
    let s = Setup::new();
    *s.a.contract.lock().unwrap() = Some("0.9.0".into());
    assert_eq!(s.hub().inspect_adapter(A).unwrap().contract, "0.9.0");
    assert_eq!(s.hub().connect_adapter(A).unwrap_err().code, Code::NotPossible);
    assert_eq!(s.hub().adapters(), []);

    s.hub().connect_adapter(B).unwrap();
    s.b.crash();
    *s.b.contract.lock().unwrap() = Some("0.9.0".into());
    s.b.load("Bb");
    eventually("incompatible", || s.state(B) == AdapterState::Incompatible);
    assert_eq!(s.listed(B), 0);
    assert_eq!(s.hub().window(&place(B, "direct"), None, 5).unwrap_err().code, Code::NotPossible);
}

#[test]
fn a_hanging_adapter_delays_nobody() {
    let s = Setup::connected();
    s.a.mock().unwrap().delay(Duration::from_secs(1));
    std::thread::scope(|scope| {
        let calls: Vec<_> = (0..8).map(|_| scope.spawn(|| s.hub().window(&place(A, "direct"), None, 5))).collect();
        std::thread::sleep(Duration::from_millis(50));
        prompt(|| s.hub().adapters());
        prompt(|| assert_eq!(s.hub().conversations().len(), 18));
        prompt(|| s.hub().window(&place(B, "direct"), None, 5)).unwrap();
        prompt(|| s.hub().act(&place(B, "direct"), send(&s, B, "quick"))).unwrap();
        eventually("b's list goes on", || s.preview(&place(B, "direct")).as_deref() == Some("quick"));
        // It gets a few calls at a time, so that it can't take every thread.
        let refused = calls.into_iter().map(|c| c.join().unwrap()).filter(|r| r.is_err()).count();
        assert_eq!(refused, 2);
    });
    prompt(|| s.hub().disconnect_adapter(A)).unwrap();
}

#[test]
fn a_misbehaving_adapter_breaks_only_itself() {
    let s = Setup::connected();
    *s.a.oversized.lock().unwrap() = true;
    assert_eq!(s.hub().window(&place(A, "direct"), None, 3).unwrap_err().code, Code::Failed);
    assert_eq!(s.hub().window(&place(B, "group"), None, 1000).unwrap().messages.len(), MAX_WINDOW as usize);
    assert_eq!(s.hub().window(&place(B, "group"), None, -1).unwrap_err().code, Code::Invalid);

    *s.a.unreadable.lock().unwrap() = true;
    assert_eq!(s.hub().window(&place(A, "direct"), None, 3).unwrap_err().code, Code::Failed);
    eventually("given up on", || s.state(A) == AdapterState::Incompatible);
    assert_eq!((s.state(B), s.listed(B)), (AdapterState::Running, 9));
}

#[test]
fn a_stopped_adapter_stays_listed_and_comes_back() {
    let mut s = Setup::connected();
    s.a.crash();
    eventually("stopped", || s.state(A) == AdapterState::NotRunning);
    let gone = s.hub().adapters().remove(0);
    assert_eq!((gone.info.protocol.as_str(), gone.accounts.len()), ("Aa", 0));
    assert_eq!((s.listed(A), s.listed(B)), (0, 9));
    assert_eq!(s.hub().act(&place(A, "direct"), send(&s, A, "x")).unwrap_err().code, Code::Unavailable);
    s.hub().act(&place(B, "direct"), send(&s, B, "y")).unwrap();

    // Known by name even to a hub that has never heard it.
    s.restart();
    assert_eq!((s.state(A), s.hub().adapters()[0].info.protocol.as_str()), (AdapterState::NotRunning, "Aa"));

    s.a.load("Aa two");
    eventually("back", || s.state(A) == AdapterState::Running && s.listed(A) == 9);
    assert_eq!(s.hub().adapters()[0].info.protocol, "Aa two");
    s.events.lock().unwrap().clear();
    s.a.mock().unwrap().receive(ACCOUNT, "direct", "@alice:mock", "again").unwrap();
    eventually("events again", || s.heard(&Event::Changed(place(A, "direct"))));
}

#[test]
fn a_restart_too_quick_to_be_seen_shows_as_another_run() {
    let s = Setup::connected();
    let asked = send(&s, A, "once");
    let sent = s.hub().act(&place(A, "direct"), asked.clone()).unwrap();
    assert_eq!(s.hub().act(&place(A, "direct"), asked.clone()).unwrap(), sent);
    let before = run_of(s.hub(), A);
    s.events.lock().unwrap().clear();
    s.a.crash();
    s.a.load("Aa");
    // Also before the hub has noticed anything.
    assert_eq!(s.hub().act(&place(A, "direct"), asked).unwrap_err().code, Code::Unavailable);
    eventually("another run", || !["", &before].contains(&run_of(s.hub(), A).as_str()));
    eventually("told", || s.heard(&Event::AdaptersChanged));
    s.hub().act(&place(A, "direct"), send(&s, A, "goes on")).unwrap();
}

#[test]
fn an_adapter_that_stopped_without_saying_so_is_noticed() {
    let s = Setup::connected();
    *s.a.down.lock().unwrap() = true;
    eventually("noticed", || s.state(A) == AdapterState::NotRunning);
    *s.a.down.lock().unwrap() = false;
    eventually("back", || s.state(A) == AdapterState::Running && s.listed(A) == 9);
}

#[test]
fn disconnecting_forgets_the_adapter_and_keeps_its_marks() {
    let mut s = Setup::connected();
    let mark = Mark { pinned: true, ..Mark::default() };
    s.hub().set_mark(&place(A, "direct"), mark.clone()).unwrap();
    s.hub().disconnect_adapter(A).unwrap();
    assert_eq!((s.hub().adapters().len(), s.listed(A), s.listed(B)), (1, 0, 9));
    assert_eq!(s.hub().act(&place(A, "direct"), send(&s, A, "x")).unwrap_err().code, Code::NotFound);
    eventually("nobody listens", || s.a.listeners.lock().unwrap().is_empty());
    s.restart();
    assert_eq!(s.hub().adapters().len(), 1);
    s.hub().connect_adapter(A).unwrap();
    assert_eq!(s.hub().conversations()[0].mark, mark);
}

#[test]
fn a_chat_can_be_marked_unread_whatever_its_protocol() {
    let mut s = Setup::connected();
    // Only the first has such a mark of its own.
    s.b.mock().unwrap().configure(Config { marks_unread: false, ..Config::default() });
    let marked = |s: &Setup, p: &Place| s.hub().conversations().into_iter().find(|l| l.place == *p).unwrap().conversation.marked_unread;
    let both = [place(A, "group"), place(B, "group")];
    for p in &both {
        s.hub().act(p, Action::MarkUnread { on: true }).unwrap();
        eventually("marked", || marked(&s, p));
    }
    s.restart();
    eventually("both are back", || s.hub().conversations().len() == 18);
    for p in &both {
        assert!(marked(&s, p), "{p:?} after a restart");
        s.hub().act(p, Action::MarkUnread { on: false }).unwrap();
        eventually("not marked", || !marked(&s, p));
        s.hub().act(p, Action::MarkUnread { on: true }).unwrap();
        let key = s.hub().window(p, None, 1).unwrap().messages[0].key.clone();
        s.hub().act(p, Action::MarkRead { key }).unwrap();
        eventually("read", || !marked(&s, p));
    }
    assert_eq!(s.hub().act(&place(B, "none"), Action::MarkUnread { on: true }).unwrap_err().code, Code::NotFound);
}

#[test]
fn spaces_keep_only_channels_that_are_listed() {
    let s = Setup::connected();
    let channels = |module: &str| {
        let space = s.hub().spaces().into_iter().find(|l| l.module == module).unwrap().space;
        space.sections.into_iter().flat_map(|s| s.conversations).collect::<Vec<_>>()
    };
    assert_eq!(s.hub().spaces().len(), 2);
    assert_eq!(channels(A), ["general", "kittens", "lobby"]);
    s.hub().leave(&place(A, "kittens")).unwrap();
    eventually("gone", || channels(A) == ["general", "lobby"]);
    s.hub().accept_invite(&place(A, "lobby")).unwrap();
    s.hub().disconnect_adapter(B).unwrap();
    assert_eq!(s.hub().spaces().len(), 1);
}

#[test]
fn a_message_answers_its_picture_as_a_data_url() {
    let s = Setup::connected();
    let at = place(A, "group");
    let image = NewImage { name: "a.txt".into(), mime: "image/png".into(), width: 1, height: 1, data: "bm8=".into() };
    let sent = s
        .hub()
        .act(&at, Action::Send { text: "".into(), reply_to: None, request: "broken".into(), run: run_of(s.hub(), A), image: Some(image) });
    assert_eq!(s.hub().image(&at, &sent.unwrap().unwrap()).unwrap_err().code, Code::NotPossible);
    let all = s.hub().window(&at, None, 200).unwrap().messages;
    let cat = all.iter().find(|m| matches!(&m.body, Body::Media { name, .. } if name == "cat.png")).unwrap();
    assert!(s.hub().image(&at, &cat.key).unwrap().starts_with("data:image/png;base64,"));
    let text = all.iter().find(|m| matches!(m.body, Body::Text { .. })).unwrap();
    assert_eq!(s.hub().image(&at, &text.key).unwrap_err().code, Code::NotPossible);
}

#[test]
fn a_file_is_sent_and_saved_as_it_is() {
    let s = Setup::connected();
    let at = place(A, "group");
    let (from, to) = (s.dir.join("trip.txt"), s.dir.join("Downloads"));
    std::fs::write(&from, "to the sea").unwrap();
    let file = s.hub().open_file(from.to_str().unwrap(), 10).unwrap();
    assert_eq!(s.hub().open_file(from.to_str().unwrap(), 9).unwrap_err().code, Code::Invalid);
    let action = Action::SendFile { text: "".into(), reply_to: None, request: "file".into(), run: run_of(s.hub(), A), file };
    let key = s.hub().act(&at, action).unwrap().unwrap();
    assert_eq!(s.hub().save_file(&at, &key, to.to_str().unwrap(), "trip.txt").unwrap(), "trip.txt");
    assert_eq!(std::fs::read(to.join("trip.txt")).unwrap(), b"to the sea");
    assert_eq!(s.hub().image(&at, &key).unwrap_err().code, Code::NotPossible, "it is no picture");
    assert!(s.hub().play(&at, &key).is_err(), "nor a recording");
}

#[test]
fn a_direct_chats_mark_belongs_to_the_person() {
    let mut s = Setup::connected();
    let find = |s: &Setup, id: &str| s.hub().conversations().into_iter().find(|l| l.place == place(A, id)).unwrap();
    s.hub().set_mark(&place(A, "ended"), Mark { pinned: true, muted: false, name: Some("Al".into()) }).unwrap();
    s.restart();
    eventually("both are back", || s.hub().conversations().len() == 18);
    // Another chat with the same person has it all, and the same person elsewhere has none of it.
    assert_eq!(find(&s, "direct").mark, Mark { pinned: true, muted: false, name: Some("Al".into()) });
    assert_eq!(s.hub().people(), [Person { module: A.into(), address: "@alice:mock".into(), name: "Al".into(), verified: false }]);
    assert!(s.hub().conversations().iter().all(|l| l.place.module == A || l.mark == Mark::default()));
    s.hub().name_person(A, "@alice:mock", "").unwrap();
    assert_eq!(find(&s, "direct").mark, Mark { pinned: true, ..Mark::default() });
    assert!(s.hub().people().is_empty());
    assert_eq!(s.hub().name_person("other", "x", "y").unwrap_err().code, Code::NotFound);
}

#[test]
fn a_verified_person_is_known_by_address_alone() {
    let mut s = Setup::connected();
    s.b.mock().unwrap().configure(Config { address_is_key: false, ..Config::default() });
    eventually("not keys", || s.hub().adapters().iter().any(|a| a.module == B && !a.info.address_is_key));
    let person = |address: &str, name: &str, verified| Person { module: A.into(), address: address.into(), name: name.into(), verified };
    s.hub().name_person(A, "@alice:mock", "Al").unwrap();
    s.hub().name_person(A, "@al2:mock", "Al").unwrap();
    s.hub().verify_person(A, "@alice:mock", true).unwrap();
    s.hub().verify_person(A, "@bob:mock", true).unwrap();
    assert_eq!(s.hub().verify_person(B, "@alice:mock", true).unwrap_err().code, Code::NotPossible);
    assert_eq!(s.hub().verify_person(A, "", true).unwrap_err().code, Code::Invalid);
    assert_eq!(s.hub().verify_person("other", "x", true).unwrap_err().code, Code::NotFound);
    s.restart();
    // The same name at another address, and the same address elsewhere, are somebody else.
    let all = [person("@al2:mock", "Al", false), person("@alice:mock", "Al", true), person("@bob:mock", "", true)];
    assert_eq!(s.hub().people(), all);

    s.hub().name_person(A, "@alice:mock", "").unwrap();
    s.hub().verify_person(A, "@bob:mock", false).unwrap();
    assert_eq!(s.hub().people(), [person("@al2:mock", "Al", false), person("@alice:mock", "", true)]);
}

/// Written by the version before there were verified people.
#[test]
fn an_older_file_still_loads() {
    let mut s = Setup::connected();
    s.hub().name_person(A, "@alice:mock", "Al").unwrap();
    s.hub = None;
    let file = s.dir.join("hub.json");
    let mut saved: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert!(saved.as_object_mut().unwrap().remove("verified").is_some());
    for module in [A, B] {
        for later in ["address_is_key", "icon"] {
            assert!(saved["adapters"][module].as_object_mut().unwrap().remove(later).is_some());
        }
    }
    std::fs::write(&file, saved.to_string()).unwrap();
    s.a.crash();
    s.restart();
    let adapter = s.hub().adapters().remove(0);
    assert_eq!((adapter.info.protocol.as_str(), adapter.info.address_is_key), ("Aa", false));
    assert_eq!(s.hub().people().len(), 1);
}

#[test]
fn spaces_have_marks_and_the_ui_keeps_its_state() {
    let mut s = Setup::connected();
    let muted = Mark { muted: true, ..Mark::default() };
    s.hub().set_space_mark(B, ACCOUNT, "club", muted.clone()).unwrap();
    s.hub().set_ui_state("{\"tab\":1}".into()).unwrap();
    assert_eq!(s.hub().set_ui_state("x".repeat(MAX_UI_STATE + 1)).unwrap_err().code, Code::Invalid);
    s.restart();
    eventually("both are back", || s.hub().spaces().len() == 2);
    let marks: Vec<_> = s.hub().spaces().into_iter().map(|s| (s.module, s.mark)).collect();
    assert_eq!(marks, [(A.to_owned(), Mark::default()), (B.to_owned(), muted)]);
    assert_eq!(s.hub().ui_state(), "{\"tab\":1}");
    let threads = s.hub().threads(&place(A, "general")).unwrap();
    assert_eq!(threads.len(), 1);
}
