//! What the UI wrote down of what people typed, encrypted in a file of its own. `store` never has any of it.
//!
//! The file says where its key is: in the system keyring, or in a file beside it if there is no keyring.
//! Nothing here may end up in a log or an error: not the text, not the key.

use crate::{lock, store};
use chacha20poly1305::aead::{Aead, Generate, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use hurdling_cats_interface::contract::{Code, Error, Result};
use hurdling_cats_interface::hub::{Kept, KeyIn, MAX_KEPT};
use hurdling_cats_interface::keys::{self, Attributes};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub type Key = [u8; 32];

/// Names the format. Another version gets another one.
const MAGIC: &[u8] = b"hurdling-cats kept 1\n";
const ID: usize = 16;
const NONCE: usize = 24;

/// A place for keys that this computer protects. Its calls may wait for the person to type a password.
pub trait Keyring: Send + 'static {
    /// Keeps a key under a new name. Answers `false` if there is no keyring here.
    fn keep(&self, name: &str, key: &Key) -> std::result::Result<bool, String>;
    /// `None` if the keyring is open and doesn't have it.
    fn find(&self, name: &str) -> std::result::Result<Option<Vec<u8>>, String>;
}

pub struct Keeper(Arc<Mutex<State>>);

enum State {
    /// The keyring hasn't answered yet.
    Opening,
    /// Nothing can be kept, and whatever is in the file stays as it is.
    Shut(String),
    Open(Opened),
}

struct Opened {
    file: PathBuf,
    /// `MAGIC`, where the key is, and the key's name.
    head: Vec<u8>,
    key_in: KeyIn,
    key: Key,
    text: String,
}

impl Keeper {
    /// Opens the file on a thread of its own, however long the keyring takes.
    pub fn open(dir: &Path, keyring: Box<dyn Keyring>) -> Self {
        let state = Arc::new(Mutex::new(State::Opening));
        let (file, opening) = (dir.join("kept"), state.clone());
        std::thread::spawn(move || {
            let opened = Opened::open(file, &*keyring);
            *lock(&opening) = opened.map_or_else(State::Shut, State::Open);
        });
        Keeper(state)
    }

    fn with<T>(&self, f: impl FnOnce(&mut Opened) -> Result<T>) -> Result<T> {
        match &mut *lock(&self.0) {
            State::Opening => Err(Error::new(Code::Unavailable, "The system keyring hasn't answered yet.")),
            State::Shut(why) => Err(Error::new(Code::Failed, why.clone())),
            State::Open(opened) => f(opened),
        }
    }

    pub fn kept(&self) -> Result<Kept> {
        self.with(|o| Ok(Kept { text: o.text.clone(), key_in: o.key_in }))
    }

    pub fn set(&self, text: String) -> Result<()> {
        if text.len() > MAX_KEPT {
            return Err(Error::new(Code::Invalid, "too much to keep"));
        }
        self.with(|o| {
            o.write(&text).map_err(|e| Error::new(Code::Failed, format!("could not save: {e}")))?;
            o.text = text;
            Ok(())
        })
    }
}

impl Opened {
    /// Fails if the keyring or the disk does, and then has changed nothing. A file that can't be read is set aside.
    fn open(file: PathBuf, keyring: &dyn Keyring) -> std::result::Result<Self, String> {
        let why = match fs::read(&file) {
            Ok(bytes) => match Self::read(&file, &bytes, keyring)? {
                Some(opened) => return Ok(opened.move_key(keyring)),
                None => "it is damaged, of another version, or its key is gone".into(),
            },
            Err(e) if e.kind() == ErrorKind::NotFound => return Self::create(file, keyring),
            Err(e) => e.to_string(),
        };
        let aside = aside(&file, (1..).find(|&n| !aside(&file, n).exists()).unwrap_or_default());
        eprintln!("hurdling_cats: {} is unreadable ({why}), moving it to {}", file.display(), aside.display());
        fs::rename(&file, aside).map_err(|e| format!("The file with unsent messages can't be read or moved: {e}"))?;
        Self::create(file, keyring)
    }

    fn read(file: &Path, bytes: &[u8], keyring: &dyn Keyring) -> std::result::Result<Option<Self>, String> {
        let length = MAGIC.len() + 1 + ID;
        let Some((head, sealed)) = bytes.split_at_checked(length).filter(|(head, _)| head.starts_with(MAGIC)) else {
            return Ok(None);
        };
        let (key_in, key) = match head[MAGIC.len()] {
            b'k' => (KeyIn::Keyring, keyring.find(&name(&head[MAGIC.len() + 1..]))?),
            b'f' => (KeyIn::File, fs::read(key_file(file)).ok()),
            _ => return Ok(None),
        };
        let Some(key) = key.and_then(|k| Key::try_from(k).ok()) else { return Ok(None) };
        let text = sealed.split_first_chunk::<NONCE>().and_then(|(nonce, sealed)| {
            let sealed = Payload { msg: sealed, aad: head };
            let text = XChaCha20Poly1305::new(&key.into()).decrypt(&XNonce::from(*nonce), sealed).ok()?;
            String::from_utf8(text).ok()
        });
        Ok(text.map(|text| Opened { file: file.into(), head: head.into(), key_in, key, text }))
    }

    /// Into the keyring, once there is one.
    fn move_key(self, keyring: &dyn Keyring) -> Self {
        let id = name(&self.head[MAGIC.len() + 1..]);
        if self.key_in == KeyIn::Keyring || keyring.keep(&id, &self.key) != Ok(true) {
            return self;
        }
        let mut head = self.head.clone();
        head[MAGIC.len()] = b'k';
        let moved = Opened { head, key_in: KeyIn::Keyring, file: self.file.clone(), key: self.key, text: self.text.clone() };
        let found = keyring.find(&id).ok().flatten().is_some_and(|k| k == self.key);
        if !found || moved.write(&moved.text).is_err() {
            return self;
        }
        // What was set aside may still need it.
        if !aside(&self.file, 1).exists() {
            let _ = fs::remove_file(key_file(&self.file));
        }
        moved
    }

    fn create(file: PathBuf, keyring: &dyn Keyring) -> std::result::Result<Self, String> {
        let (id, key) = (<[u8; ID]>::generate(), Key::generate());
        let cant = |e| format!("Nothing can be written where unsent messages are kept: {e}");
        let (key_in, key) = if keyring.keep(&name(&id), &key)? {
            (KeyIn::Keyring, key)
        } else {
            // One that is there may also open what was set aside.
            let old = fs::read(key_file(&file)).ok().and_then(|k| Key::try_from(k).ok());
            if old.is_none() {
                store::write(&key_file(&file), &key).map_err(cant)?;
            }
            (KeyIn::File, old.unwrap_or(key))
        };
        let head = [MAGIC, if key_in == KeyIn::Keyring { b"k" } else { b"f" }, &id].concat();
        let opened = Opened { file, head, key_in, key, text: String::new() };
        // At once, as only the file says which key in the keyring is its own.
        opened.write("").map_err(cant)?;
        Ok(opened)
    }

    fn write(&self, text: &str) -> std::io::Result<()> {
        let nonce = XNonce::generate();
        let sealed = XChaCha20Poly1305::new(&self.key.into())
            .encrypt(&nonce, Payload { msg: text.as_bytes(), aad: &self.head })
            .map_err(|_| std::io::Error::other("it can't be encrypted"))?;
        store::write(&self.file, &[&self.head, nonce.as_slice(), &sealed].concat())
    }
}

fn key_file(file: &Path) -> PathBuf {
    file.with_extension("key")
}

fn aside(file: &Path, n: u32) -> PathBuf {
    file.with_extension(format!("unreadable-{n}"))
}

fn name(id: &[u8]) -> String {
    id.iter().map(|b| format!("{b:02x}")).collect()
}

/// The one of the desktop, through the Secret Service.
pub struct SystemKeyring;

impl Keyring for SystemKeyring {
    fn keep(&self, name: &str, key: &Key) -> std::result::Result<bool, String> {
        keys::keep("Hurdling Cats: key for unsent messages", attributes(name), *key, false)
    }

    fn find(&self, name: &str) -> std::result::Result<Option<Vec<u8>>, String> {
        keys::find(attributes(name))
    }
}

fn attributes(name: &str) -> Attributes {
    Attributes(vec![("application", "hurdling-cats".into()), ("kept", name.into())])
}
