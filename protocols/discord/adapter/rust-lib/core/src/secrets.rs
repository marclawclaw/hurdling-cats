//! Where the bot's token is kept: the system keyring, or else a file only this user can read.

use crate::saved::write_private;
use secret_service::{EncryptionType, Error, SecretService};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, fs, io::ErrorKind, path::Path, time::Duration};
use tokio::time::timeout;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TokenIn {
    Keyring,
    /// Not encrypted.
    File,
}

const FILE: &str = "token";
const NO_ANSWER: Duration = Duration::from_secs(5);
/// The keyring may be asking the person for its password.
const PROMPT: Duration = Duration::from_secs(120);

/// Whether the keyring answers and has a place to keep a token.
pub async fn keyring_present() -> bool {
    timeout(NO_ANSWER, async {
        let keyring = SecretService::connect(EncryptionType::Dh).await?;
        keyring.get_default_collection().await.map(drop)
    })
    .await
    .is_ok_and(|r| r.is_ok())
}

/// Keeps the token of the bot `id`, in place of an earlier one.
pub async fn keep(dir: &Path, id: &str, token: &str) -> Result<TokenIn, String> {
    if !keyring_present().await {
        write_private(&dir.join(FILE), token.as_bytes()).map_err(|e| format!("The token can't be kept: {e}"))?;
        return Ok(TokenIn::File);
    }
    keyring(async {
        let keyring = SecretService::connect(EncryptionType::Dh).await?;
        let place = keyring.get_default_collection().await?;
        place.ensure_unlocked().await.or(place.unlock().await)?;
        place.create_item("Hurdling Cats: Discord bot token", attributes(id), token.as_bytes(), true, "text/plain").await?;
        Ok(())
    })
    .await?;
    let _ = fs::remove_file(dir.join(FILE));
    Ok(TokenIn::Keyring)
}

pub async fn load(dir: &Path, id: &str, token_in: TokenIn) -> Result<String, String> {
    let token = match token_in {
        TokenIn::File => fs::read(dir.join(FILE)).map_err(|e| format!("The file with the bot's token can't be read: {e}"))?,
        TokenIn::Keyring => {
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
    String::from_utf8(token).map_err(|_| "The bot's token is damaged.".into())
}

pub async fn delete(dir: &Path, id: &str, token_in: TokenIn) -> Result<(), String> {
    if token_in == TokenIn::File {
        return match fs::remove_file(dir.join(FILE)) {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(format!("The file with the token can't be deleted: {e}")),
            _ => Ok(()),
        };
    }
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
    HashMap::from([("application", "hurdling-cats"), ("protocol", "discord"), ("account", id)])
}

async fn keyring<T>(work: impl Future<Output = Result<T, Error>>) -> Result<T, String> {
    match timeout(PROMPT, work).await {
        Ok(Ok(t)) => Ok(t),
        Ok(Err(Error::Prompt | Error::Locked)) => Err("The system keyring is locked.".into()),
        Ok(Err(Error::NoResult)) => Err("The system keyring no longer has the bot's token.".into()),
        Ok(Err(e)) => Err(format!("The system keyring failed: {e}")),
        Err(_) => Err("The system keyring didn't answer.".into()),
    }
}
