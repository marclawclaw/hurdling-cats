//! The key that encrypts the account's files, and where it is kept: see `keys`.

use crate::interface::keys::{self, Place};
pub use crate::interface::keys::{Key, KeyIn, write_private};
use matrix_sdk_store_encryption::StoreCipher;
use serde::{Serialize, de::DeserializeOwned};
use std::fs;
use std::path::{Path, PathBuf};
use tokio::task::spawn_blocking;

fn place(dir: &Path, id: &str) -> Place {
    Place { dir: dir.into(), label: "Hurdling Cats: Matrix account key", protocol: "matrix", id: id.into() }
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

/// Written whole or not at all, since it holds tokens that can be used only once.
pub fn seal(path: &Path, key: &Key, value: &impl Serialize) -> Result<(), String> {
    let cipher = StoreCipher::new().map_err(text)?;
    let sealed = (cipher.export_with_key(key).map_err(text)?, cipher.encrypt_value(value).map_err(text)?);
    write_private(path, &serde_json::to_vec(&sealed).map_err(text)?).map_err(text)
}

pub fn unseal<T: DeserializeOwned>(path: &Path, key: &Key) -> Result<T, String> {
    let (cipher, value): (Vec<u8>, Vec<u8>) = serde_json::from_slice(&fs::read(path).map_err(text)?).map_err(text)?;
    StoreCipher::import_with_key(key, &cipher).map_err(text)?.decrypt_value(&value).map_err(text)
}

fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}
