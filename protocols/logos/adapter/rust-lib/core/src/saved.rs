//! The only thing the adapter writes to disk: no message text, names of people or keys, and nothing of a temporary
//! identity.
//! Of a link to a group it has who used it, and not the code.
//! chat_module keeps the history itself.

use crate::community;
use crate::joining::Invitation;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Saved {
    /// The network the person chose, once they have started the account here.
    pub preset: Option<String>,
    /// The private networks that were joined.
    #[serde(default)]
    pub joined: Vec<community::Invitation>,
    /// The id of the one of them that was chosen, if it isn't one of Logos' networks.
    #[serde(default)]
    pub private: Option<String>,
    /// Whether to send through the mix network or not at all.
    #[serde(default)]
    pub hide: bool,
    /// When the adapter first ran: what arrived before counts as read.
    pub since: u64,
    /// By conversation id and "/texts", the `seq` of the newest text seen. By the id and "/pictures", that of the newest picture.
    /// By the id alone, the time of the newest text, from before those went by it.
    pub read: BTreeMap<String, u64>,
    /// The addresses of our identities by the network they are for: a private one's id, or "" for Logos' own. So that they can be
    /// shown while chat_module doesn't answer. None of a temporary one.
    #[serde(default)]
    pub identities: BTreeMap<String, Vec<String>>,
    /// Our links to groups, by the names of their codes.
    #[serde(default)]
    pub invitations: BTreeMap<String, Invitation>,
}

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

pub struct File(PathBuf);

impl File {
    pub fn open(dir: &Path) -> (File, Saved) {
        let path = dir.join("state.json");
        let saved = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok());
        let file = File(path);
        let saved = saved.unwrap_or_else(|| {
            let saved = Saved { since: now_ms(), ..Saved::default() };
            file.write(&saved);
            saved
        });
        (file, saved)
    }

    /// Answers whether it worked.
    pub fn write(&self, saved: &Saved) -> bool {
        let new = self.0.with_extension("new");
        let written = (|| {
            std::fs::create_dir_all(self.0.parent().unwrap_or(Path::new(".")))?;
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create(true).truncate(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
            options.open(&new)?.write_all(&serde_json::to_vec(saved)?)?;
            std::fs::rename(&new, &self.0)
        })();
        if let Err(e) = &written {
            eprintln!("hurdling_cats_logos: cannot save state: {e}");
        }
        written.is_ok()
    }
}
