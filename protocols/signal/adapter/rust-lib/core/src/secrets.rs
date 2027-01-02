//! The key that encrypts the account's files, and where it is kept: see `keys`.

use crate::interface::keys::{self, Place};
pub use crate::interface::keys::{Key, KeyIn, write_private};
use std::path::{Path, PathBuf};
use tokio::task::spawn_blocking;

fn place(dir: &Path, id: &str) -> Place {
    Place { dir: dir.into(), label: "Hurdling Cats: Signal account key", protocol: "signal", id: id.into() }
}

/// Whether there is a keyring.
pub async fn keyring_present() -> bool {
    spawn_blocking(keys::keyring_present).await.unwrap_or_default()
}

/// Makes the key for what is kept in `dir`, which `id` names in the keyring.
pub async fn create(dir: &Path, id: &str) -> Result<(Key, KeyIn), String> {
    let place = place(dir, id);
    spawn_blocking(move || place.create()).await.map_err(text)?
}

/// Answers where it is now. `note` is the file that says so, and its contents once the key is in the keyring.
pub async fn load(dir: &Path, id: &str, key_in: KeyIn, note: (PathBuf, Vec<u8>)) -> Result<(Key, KeyIn), String> {
    let place = place(dir, id);
    spawn_blocking(move || place.load(key_in, (&note.0, &note.1))).await.map_err(text)?
}

pub async fn delete(id: &str) -> Result<(), String> {
    let place = place(Path::new(""), id);
    spawn_blocking(move || place.delete()).await.map_err(text)?
}

fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}
