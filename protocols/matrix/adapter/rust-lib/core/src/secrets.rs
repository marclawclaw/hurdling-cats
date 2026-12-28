//! The key that encrypts the account's files, and where it is kept.

use matrix_sdk_store_encryption::StoreCipher;
use secret_service::{EncryptionType, Error, SecretService};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{collections::HashMap, fs, io::Write as _, os::unix::fs::OpenOptionsExt as _, path::Path, time::Duration};
use tokio::time::timeout;

pub type Key = [u8; 32];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyIn {
    Keyring,
    /// Beside the files it encrypts, readable by this user: it protects little.
    File,
}

const NO_ANSWER: Duration = Duration::from_secs(5);
/// The keyring may be asking the person for its password.
const PROMPT: Duration = Duration::from_secs(120);

/// Whether the keyring answers and has a place to keep a key.
pub async fn keyring_present() -> bool {
    timeout(NO_ANSWER, async {
        let keyring = SecretService::connect(EncryptionType::Dh).await?;
        keyring.get_default_collection().await.map(drop)
    })
    .await
    .is_ok_and(|r| r.is_ok())
}

/// Makes the key for the account directory `dir`, whose `id` names it in the keyring.
pub async fn create(dir: &Path, id: &str) -> Result<(Key, KeyIn), String> {
    let mut key = Key::default();
    fs::File::open("/dev/urandom").and_then(|mut f| std::io::Read::read_exact(&mut f, &mut key)).map_err(text)?;
    if !keyring_present().await {
        write_private(&dir.join("key"), &key).map_err(text)?;
        return Ok((key, KeyIn::File));
    }
    keyring(async {
        let keyring = SecretService::connect(EncryptionType::Dh).await?;
        let place = keyring.get_default_collection().await?;
        place.ensure_unlocked().await.or(place.unlock().await)?;
        place.create_item("Hurdling Cats: Matrix account key", attributes(id), &key, true, "application/octet-stream").await?;
        Ok(())
    })
    .await?;
    Ok((key, KeyIn::Keyring))
}

pub async fn load(dir: &Path, id: &str, key_in: KeyIn) -> Result<Key, String> {
    let key = match key_in {
        KeyIn::File => fs::read(dir.join("key")).map_err(|e| format!("The file with this account's key can't be read: {e}"))?,
        KeyIn::Keyring => {
            keyring(async {
                let keyring = SecretService::connect(EncryptionType::Dh).await?;
                let found = keyring.search_items(attributes(id)).await?;
                if let Some(item) = found.unlocked.first() {
                    return item.get_secret().await;
                }
                let item = found.locked.first().ok_or(Error::NoResult)?;
                item.unlock().await?;
                item.get_secret().await
            })
            .await?
        }
    };
    key.try_into().map_err(|_| "This account's key is damaged.".into())
}

pub async fn delete(id: &str) -> Result<(), String> {
    keyring(async {
        let keyring = SecretService::connect(EncryptionType::Dh).await?;
        let found = keyring.search_items(attributes(id)).await?;
        for item in found.unlocked.iter().chain(&found.locked) {
            item.unlock().await?;
            item.delete().await?;
        }
        Ok(())
    })
    .await
}

fn attributes(id: &str) -> HashMap<&str, &str> {
    HashMap::from([("application", "hurdling-cats"), ("protocol", "matrix"), ("account", id)])
}

async fn keyring<T>(work: impl Future<Output = Result<T, Error>>) -> Result<T, String> {
    match timeout(PROMPT, work).await {
        Ok(Ok(t)) => Ok(t),
        Ok(Err(Error::Prompt | Error::Locked)) => Err("The system keyring is locked.".into()),
        Ok(Err(Error::NoResult)) => Err("The system keyring no longer has this account's key.".into()),
        Ok(Err(e)) => Err(format!("The system keyring failed: {e}")),
        Err(_) => Err("The system keyring didn't answer.".into()),
    }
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

pub fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let new = path.with_extension("new");
    let mut file = fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&new)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    fs::rename(new, path)
}

fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}
