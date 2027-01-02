//! Where the key lies that encrypts an adapter's or the hub's files: in the system keyring, or else in a file beside them,
//! which protects little. These calls may wait for the person to type a password, so never make them from an async task.

pub use crate::hub::KeyIn;
use secret_service::blocking::{Collection, SecretService};
use secret_service::{EncryptionType, Error};
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

pub type Key = [u8; 32];

/// A keyring that runs answers this fast, if it doesn't have to ask the person.
const NO_ANSWER: Duration = Duration::from_secs(5);
const PROMPT: Duration = Duration::from_secs(120);

/// One key: what the keyring calls it, and the directory of the files it encrypts.
#[derive(Clone, Debug)]
pub struct Place {
    pub dir: PathBuf,
    /// For the person, who sees it in their keyring.
    pub label: &'static str,
    pub protocol: &'static str,
    pub id: String,
}

/// Whether there is a keyring. It may be one that has never been used.
pub fn keyring_present() -> bool {
    within(NO_ANSWER, || SecretService::connect(EncryptionType::Dh).map(drop)).is_ok()
}

impl Place {
    pub fn create(&self) -> Result<(Key, KeyIn), String> {
        let mut key = Key::default();
        File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut key)).map_err(text)?;
        if self.keep(key, true)? {
            return Ok((key, KeyIn::Keyring));
        }
        write_private(&self.file(), &key).map_err(text)?;
        Ok((key, KeyIn::File))
    }

    /// Answers where the key is now: one in a file moves to the keyring once there is one. `note` is the file that says
    /// where it is, and what that has to say once it has moved.
    pub fn load(&self, key_in: KeyIn, note: (&Path, &[u8])) -> Result<(Key, KeyIn), String> {
        if key_in == KeyIn::Keyring {
            let key = key(self.find()?)?;
            // Left if it was interrupted while it moved.
            let _ = fs::remove_file(self.file());
            return Ok((key, KeyIn::Keyring));
        }
        let key = key(fs::read(self.file()).map_err(|e| format!("The file with the key can't be read: {e}"))?)?;
        let moved = || self.keep(key, false) == Ok(true) && self.find().is_ok_and(|k| k == key) && write_private(note.0, note.1).is_ok();
        if !moved() {
            return Ok((key, KeyIn::File));
        }
        let _ = fs::remove_file(self.file());
        Ok((key, KeyIn::Keyring))
    }

    pub fn delete(&self) -> Result<(), String> {
        let named = self.attributes();
        within(PROMPT, move || {
            let keyring = SecretService::connect(EncryptionType::Dh)?;
            let found = keyring.search_items(named.borrowed())?;
            for item in found.unlocked.iter().chain(&found.locked) {
                item.unlock()?;
                item.delete()?;
            }
            Ok(())
        })
    }

    fn file(&self) -> PathBuf {
        self.dir.join("key")
    }

    fn keep(&self, key: Key, asked: bool) -> Result<bool, String> {
        keep(self.label, self.attributes(), key, asked)
    }

    fn find(&self) -> Result<Vec<u8>, String> {
        find(self.attributes())?.ok_or_else(|| "The system keyring no longer has the key.".into())
    }

    fn attributes(&self) -> Attributes {
        Attributes(vec![("application", "hurdling-cats".into()), ("protocol", self.protocol.into()), ("account", self.id.clone())])
    }
}

/// What a key is found by.
#[derive(Clone, Debug)]
pub struct Attributes(pub Vec<(&'static str, String)>);

impl Attributes {
    fn borrowed(&self) -> HashMap<&str, &str> {
        self.0.iter().map(|(name, value)| (*name, value.as_str())).collect()
    }
}

/// Answers `false` if there is no keyring here. One that was never used has to be set up first, with a password, for which
/// it asks the person only if they just did something: `asked`.
pub fn keep(label: &'static str, named: Attributes, key: Key, asked: bool) -> Result<bool, String> {
    if !keyring_present() {
        return Ok(false);
    }
    within(PROMPT, move || {
        let keyring = SecretService::connect(EncryptionType::Dh)?;
        let place = match (collection(&keyring)?, asked) {
            (Some(place), _) => place,
            (None, false) => return Ok(false),
            (None, true) => match keyring.create_collection("Default keyring", "default") {
                Ok(place) => place,
                // Nobody has to have one.
                Err(_) => return Ok(false),
            },
        };
        place.ensure_unlocked().or_else(|_| place.unlock())?;
        place.create_item(label, named.borrowed(), &key, true, "application/octet-stream")?;
        Ok(true)
    })
}

/// `None` if the keyring is open and doesn't have it.
pub fn find(named: Attributes) -> Result<Option<Vec<u8>>, String> {
    within(PROMPT, move || {
        let keyring = SecretService::connect(EncryptionType::Dh)?;
        let found = keyring.search_items(named.borrowed())?;
        if let Some(item) = found.unlocked.first() {
            return item.get_secret().map(Some);
        }
        let Some(item) = found.locked.first() else { return Ok(None) };
        item.unlock()?;
        item.get_secret().map(Some)
    })
}

/// The one that the person's system uses. A keyring may have some and call none of them the default: KWallet does until
/// one is chosen.
fn collection<'a>(keyring: &'a SecretService<'a>) -> Result<Option<Collection<'a>>, Error> {
    match keyring.get_default_collection() {
        Err(Error::NoResult) => {}
        found => return found.map(Some),
    }
    // That one is forgotten when the person logs out.
    let lasts = |c: &Collection| !c.collection_path.as_str().ends_with("/session");
    Ok(keyring.get_all_collections()?.into_iter().find(lasts))
}

fn key(bytes: Vec<u8>) -> Result<Key, String> {
    bytes.try_into().map_err(|_| "The key is damaged.".into())
}

/// On a thread of its own, as a keyring may never answer.
fn within<T: Send + 'static>(limit: Duration, work: impl FnOnce() -> Result<T, Error> + Send + 'static) -> Result<T, String> {
    let (done, answer) = mpsc::channel();
    std::thread::spawn(move || done.send(work()));
    match answer.recv_timeout(limit) {
        Ok(Ok(t)) => Ok(t),
        Ok(Err(Error::Prompt | Error::Locked)) => Err("The system keyring is locked.".into()),
        Ok(Err(e)) => Err(format!("The system keyring failed: {e}")),
        Err(_) => Err("The system keyring didn't answer.".into()),
    }
}

/// Written whole or not at all, and readable by this user only.
pub fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let new = path.with_extension("new");
    let mut file = OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&new)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    fs::rename(new, path)
}

fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}
