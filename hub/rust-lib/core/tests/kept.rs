//! What people wrote and didn't send: kept encrypted, and never lost to a keyring or a damaged file.

use hurdling_cats_hub::{AdapterEvent, Connector, Hub, Key, Keyring, Pace, SystemKeyring};
use hurdling_cats_interface::contract::*;
use hurdling_cats_interface::hub::*;
use std::any::Any;
use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const TEXT: &str = "Dear Bob, the cat is out of the bag";

#[derive(Clone, Copy, Default, PartialEq)]
enum Mood {
    #[default]
    Unlocked,
    /// Asking for a password.
    Asking,
    Locked,
    Absent,
}

#[derive(Clone, Default)]
struct TestKeyring(Arc<Mutex<(Mood, Keys)>>);

type Keys = BTreeMap<String, Vec<u8>>;

impl TestKeyring {
    fn set(&self, mood: Mood) {
        self.0.lock().unwrap().0 = mood;
    }

    fn answer(&self) -> std::result::Result<Mood, String> {
        loop {
            match self.0.lock().unwrap().0 {
                Mood::Asking => {}
                Mood::Locked => return Err("The system keyring is locked.".into()),
                mood => return Ok(mood),
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

impl Keyring for TestKeyring {
    fn keep(&self, name: &str, key: &Key) -> std::result::Result<bool, String> {
        let there = self.answer()? != Mood::Absent;
        if there {
            self.0.lock().unwrap().1.insert(name.into(), key.to_vec());
        }
        Ok(there)
    }
    fn find(&self, name: &str) -> std::result::Result<Option<Vec<u8>>, String> {
        match self.answer()? {
            Mood::Absent => Err("The system keyring failed.".into()),
            _ => Ok(self.0.lock().unwrap().1.get(name).cloned()),
        }
    }
}

struct Nobody;

impl Connector for Nobody {
    fn provider(&self, _: &str) -> Arc<dyn Provider> {
        unreachable!("no adapter is connected")
    }
    fn subscribe(&self, _: &str, _: Arc<dyn Fn(AdapterEvent) + Send + Sync>) -> Box<dyn Any + Send> {
        Box::new(())
    }
}

struct Dir(PathBuf);

impl Dir {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!("hub-kept-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }

    fn start(&self, keyring: &TestKeyring) -> Hub {
        self.start_with(keyring.clone())
    }

    fn start_with(&self, keyring: impl Keyring) -> Hub {
        Hub::start(&self.0, Box::new(Nobody), Box::new(keyring), Pace::default(), Box::new(|_| {}))
    }

    fn files(&self) -> Vec<(PathBuf, Vec<u8>)> {
        let all = fs::read_dir(&self.0).unwrap().map(|f| f.unwrap().path());
        all.map(|p| (p.clone(), fs::read(p).unwrap())).collect()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The first answer that isn't "not yet".
#[track_caller]
fn kept(hub: &Hub) -> Result<Kept> {
    let start = Instant::now();
    loop {
        match hub.kept() {
            Err(e) if e.code == Code::Unavailable => assert!(start.elapsed() < Duration::from_secs(5), "never: {e}"),
            answer => return answer,
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[track_caller]
fn text(hub: &Hub) -> String {
    kept(hub).unwrap_or_else(|e| panic!("{e}")).text
}

fn has(bytes: &[u8], what: &[u8]) -> bool {
    bytes.windows(what.len()).any(|w| w == what)
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[test]
fn what_was_written_survives_a_restart_and_nobody_can_read_it_on_disk() {
    for (mood, key_in) in [(Mood::Unlocked, KeyIn::Keyring), (Mood::Absent, KeyIn::File)] {
        let (dir, keyring) = (Dir::new(), TestKeyring::default());
        keyring.set(mood);
        let hub = dir.start(&keyring);
        assert_eq!(text(&hub), "");
        hub.set_ui_state("{}".into()).unwrap();
        hub.set_kept("first".into()).unwrap();
        hub.set_kept(TEXT.into()).unwrap();
        assert_eq!(text(&hub), TEXT);
        drop(hub);

        for (path, bytes) in dir.files() {
            assert!(!has(&bytes, b"cat is out"), "{} can be read", path.display());
            assert_eq!(mode(&path), 0o600, "{}", path.display());
        }
        let back = kept(&dir.start(&keyring)).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!((back.text.as_str(), back.key_in), (TEXT, key_in));
        // The key is beside it only if there is nowhere better.
        assert_eq!(dir.0.join("kept.key").exists(), key_in == KeyIn::File);
    }
}

/// With a real keyring only under `experiments/matrix/keyring.sh`, which makes one and sets KEYRING. Without it, this is
/// a computer that has none: whoever runs this is never asked for theirs.
#[test]
fn the_systems_own_keyring_is_used_if_there_is_one() {
    let real = std::env::var_os("KEYRING").is_some();
    if !real {
        unsafe { std::env::set_var("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent") }
    }
    let dirs = [Dir::new(), Dir::new()];
    for (dir, said) in dirs.iter().zip(["one", "two"]) {
        let hub = dir.start_with(SystemKeyring);
        assert_eq!(text(&hub), "");
        hub.set_kept(said.into()).unwrap();
    }
    // Each has a key of its own.
    for (dir, said) in dirs.iter().zip(["one", "two"]) {
        let back = kept(&dir.start_with(SystemKeyring)).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!((back.text.as_str(), back.key_in), (said, if real { KeyIn::Keyring } else { KeyIn::File }));
        assert_eq!(dir.0.join("kept.key").exists(), !real);
    }
}

#[test]
fn a_key_in_a_file_moves_to_the_keyring_once_there_is_one() {
    let (dir, keyring) = (Dir::new(), TestKeyring::default());
    keyring.set(Mood::Absent);
    let hub = dir.start(&keyring);
    assert_eq!(text(&hub), "");
    hub.set_kept(TEXT.into()).unwrap();
    drop(hub);
    // One that is locked leaves everything as it was.
    for (mood, key_in) in [(Mood::Locked, KeyIn::File), (Mood::Unlocked, KeyIn::Keyring), (Mood::Unlocked, KeyIn::Keyring)] {
        keyring.set(mood);
        let back = kept(&dir.start(&keyring)).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!((back.text.as_str(), back.key_in), (TEXT, key_in));
        assert_eq!(dir.0.join("kept.key").exists(), key_in == KeyIn::File);
    }
}

#[test]
fn the_same_text_is_never_the_same_on_disk() {
    let (dir, keyring) = (Dir::new(), TestKeyring::default());
    let hub = dir.start(&keyring);
    text(&hub);
    hub.set_kept(TEXT.into()).unwrap();
    let before = fs::read(dir.0.join("kept")).unwrap();
    hub.set_kept(TEXT.into()).unwrap();
    assert_ne!(fs::read(dir.0.join("kept")).unwrap(), before);
}

#[test]
fn a_keyring_that_asks_for_a_password_holds_up_nothing_else() {
    let (dir, keyring) = (Dir::new(), TestKeyring::default());
    let hub = dir.start(&keyring);
    text(&hub);
    hub.set_kept(TEXT.into()).unwrap();
    drop(hub);

    keyring.set(Mood::Asking);
    let start = Instant::now();
    let hub = dir.start(&keyring);
    hub.set_ui_state("{}".into()).unwrap();
    assert_eq!(hub.adapters(), []);
    assert_eq!(hub.kept().err().unwrap().code, Code::Unavailable);
    assert_eq!(hub.set_kept("new".into()).unwrap_err().code, Code::Unavailable);
    assert!(start.elapsed() < Duration::from_millis(500), "took {:?}", start.elapsed());
    keyring.set(Mood::Unlocked);
    assert_eq!(text(&hub), TEXT);
}

#[test]
fn a_keyring_that_stays_shut_costs_nothing_that_was_kept() {
    let (dir, keyring) = (Dir::new(), TestKeyring::default());
    let hub = dir.start(&keyring);
    text(&hub);
    hub.set_kept(TEXT.into()).unwrap();
    drop(hub);

    for mood in [Mood::Locked, Mood::Absent] {
        keyring.set(mood);
        let before = dir.files();
        let hub = dir.start(&keyring);
        let error = kept(&hub).err().unwrap();
        assert_eq!(error.code, Code::Failed);
        assert!(error.message.contains("keyring"), "{error}");
        assert_eq!(hub.set_kept("new".into()).unwrap_err().code, Code::Failed);
        assert!(dir.files() == before);
    }
    keyring.set(Mood::Unlocked);
    assert_eq!(text(&dir.start(&keyring)), TEXT);
}

#[test]
fn a_file_that_cannot_be_opened_is_set_aside() {
    let (dir, keyring) = (Dir::new(), TestKeyring::default());
    let file = dir.0.join("kept");
    let damage: [fn(&Path, &TestKeyring); 4] = [
        |file, _| {
            let mut bytes = fs::read(file).unwrap();
            *bytes.last_mut().unwrap() ^= 1;
            fs::write(file, bytes).unwrap();
        },
        |file, _| fs::write(file, "hurdling-cats kept 1\n").unwrap(),
        |file, _| fs::write(file, "hurdling-cats kept 2\nfrom a later version, with much more in it than that").unwrap(),
        |_, keyring| keyring.0.lock().unwrap().1.clear(),
    ];
    let mut aside = Vec::new();
    for damage in damage {
        let hub = dir.start(&keyring);
        text(&hub);
        hub.set_kept(TEXT.into()).unwrap();
        drop(hub);
        damage(&file, &keyring);
        aside.push(fs::read(&file).unwrap());

        let hub = dir.start(&keyring);
        assert_eq!(text(&hub), "");
        hub.set_kept("new".into()).unwrap();
        drop(hub);
        assert_eq!(text(&dir.start(&keyring)), "new");
        for bytes in &aside {
            assert!(dir.files().iter().any(|(_, b)| b == bytes), "{} set aside, and one is gone", aside.len());
        }
    }
}

#[test]
fn what_cannot_be_saved_is_refused_without_repeating_it() {
    let (dir, keyring) = (Dir::new(), TestKeyring::default());
    let hub = dir.start(&keyring);
    text(&hub);
    hub.set_kept("x".repeat(MAX_KEPT)).unwrap();
    assert_eq!(hub.set_kept("x".repeat(MAX_KEPT + 1)).unwrap_err().code, Code::Invalid);
    hub.set_kept("before".into()).unwrap();
    fs::remove_dir_all(&dir.0).unwrap();
    let error = hub.set_kept(TEXT.into()).unwrap_err();
    assert_eq!(error.code, Code::Failed);
    assert!(!error.message.contains("cat"), "{error}");
    assert_eq!(text(&hub), "before");
}
