//! What survives a restart: the connected adapters and the marks. Never a message or a preview. Unsent messages are in `kept`.

use hurdling_cats_interface::contract::{Code, Error, Info, Result};
use hurdling_cats_interface::hub::{Mark, Place};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Saved {
    pub adapters: BTreeMap<String, Info>,
    #[serde(with = "pairs")]
    pub marks: BTreeMap<Place, Mark>,
    /// Marks of direct chats, by the other person's address in place of the conversation. Without names.
    #[serde(default, with = "pairs")]
    pub direct: BTreeMap<Place, Mark>,
    /// Marks of spaces, by the space's id in place of the conversation.
    #[serde(default, with = "pairs")]
    pub spaces: BTreeMap<Place, Mark>,
    /// By module, then address.
    #[serde(default)]
    pub people: BTreeMap<String, BTreeMap<String, String>>,
    /// Addresses that were compared with their owners, by module.
    #[serde(default)]
    pub verified: BTreeMap<String, BTreeSet<String>>,
    #[serde(default)]
    pub ui_state: String,
    /// Marked unread, where the protocol can't remember that.
    #[serde(default)]
    pub unread: BTreeSet<Place>,
}

/// JSON keys are strings, and a `Place` is not.
mod pairs {
    use super::*;
    use serde::{Deserializer, Serializer};

    pub fn serialize<S: Serializer>(marks: &BTreeMap<Place, Mark>, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.collect_seq(marks)
    }

    pub fn deserialize<'d, D: Deserializer<'d>>(d: D) -> std::result::Result<BTreeMap<Place, Mark>, D::Error> {
        Ok(Vec::<(Place, Mark)>::deserialize(d)?.into_iter().collect())
    }
}

pub struct Store(PathBuf);

impl Store {
    pub fn new(dir: &Path) -> Self {
        Store(dir.join("hub.json"))
    }

    /// A file that can't be read is set aside, so that the next save doesn't destroy it.
    pub fn load(&self) -> Saved {
        let why = match fs::read(&self.0) {
            Ok(bytes) => match serde_json::from_slice(&bytes) {
                Ok(saved) => return saved,
                // The error's text could quote a name.
                Err(e) => format!("line {}, column {}", e.line(), e.column()),
            },
            Err(e) if e.kind() == ErrorKind::NotFound => return Saved::default(),
            Err(e) => e.to_string(),
        };
        let aside = self.0.with_extension("json.unreadable");
        eprintln!("hurdling_cats: {} is unreadable ({why}), moving it to {}", self.0.display(), aside.display());
        let _ = fs::rename(&self.0, aside);
        Saved::default()
    }

    pub fn save(&self, saved: &Saved) -> Result<()> {
        self.write(saved).map_err(|e| Error::new(Code::Failed, format!("could not save: {e}")))
    }

    fn write(&self, saved: &Saved) -> std::io::Result<()> {
        write(&self.0, &serde_json::to_vec(saved)?)
    }
}

/// Written whole or not at all, and readable by this user only.
pub fn write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut new = path.as_os_str().to_owned();
    new.push(".new");
    let mut file = OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&new)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    fs::rename(&new, path)?;
    File::open(path.parent().unwrap_or(Path::new(".")))?.sync_all()
}
