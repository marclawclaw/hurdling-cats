//! What the adapter writes to disk besides the token: ids and times, never what anyone wrote.

use crate::wire::{Id, User};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write as _;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

/// `account.json`: whose token it is, so that this shows before Discord answers.
#[derive(Clone, Serialize, Deserialize)]
pub struct Known {
    pub user: User,
    /// A person's own account, not a bot.
    #[serde(default)]
    pub person: bool,
    /// The application the bot belongs to, for the invite link. 0 for a person.
    #[serde(default)]
    pub application: Id,
    pub token_in: crate::secrets::TokenIn,
}

/// `state.json`.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Saved {
    /// When the account was signed in: what is older counts as read.
    pub since: u64,
    /// The newest message read, by channel or thread. Discord keeps this for a person, but not for a bot.
    pub read: BTreeMap<Id, Id>,
    /// Discord doesn't tell a bot which direct chats it has.
    pub dms: BTreeSet<Id>,
}

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

pub fn read<T: DeserializeOwned>(path: &Path) -> Option<T> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

pub fn write(path: &Path, value: &impl Serialize) -> std::io::Result<()> {
    write_private(path, &serde_json::to_vec(value)?)
}

/// Whole or not at all, and only for this user to read.
pub fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let new = path.with_extension("new");
    let mut file = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&new)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    std::fs::rename(new, path)
}
