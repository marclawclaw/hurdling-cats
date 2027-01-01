//! Networks that a family or community runs for itself, and the invitation that lets somebody in: the file that the server in
//! our chat module's repository, phi-community-server, writes.

use hurdling_cats_interface::contract::{Code, Error, Result};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::Path;

/// The form of the invitation that we know.
const FORM: u32 = 1;
/// Much more than any invitation has.
const MOST: u64 = 16 * 1024;
const LONGEST_NAME: usize = 64;

/// Also what is saved of a network. Whoever has it can join, so it is as secret as its members want it to be.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Invitation {
    #[serde(rename = "phi_chat_network")]
    form: u32,
    /// Stays the same when the addresses change.
    pub id: String,
    pub name: String,
    pub cluster_id: u16,
    pub shards: u16,
    pub entry_nodes: Vec<String>,
    pub store_node: String,
    /// Where its directory of contacts is.
    pub directory: String,
}

/// What to say of a network before somebody joins it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Preview {
    pub id: String,
    pub name: String,
    /// The computers that it runs on.
    pub hosts: Vec<String>,
    /// Whether looking people up is hidden from whoever watches the connection.
    pub private_lookups: bool,
    /// It is one that was joined here before.
    pub known: bool,
    /// The invitation itself, on one line.
    pub text: String,
}

fn invalid(why: &str) -> Error {
    Error::new(Code::Invalid, why)
}

/// The host in a node's address, such as /dns4/chat.example.org/tcp/60000/p2p/16U….
fn node_host(node: &str) -> Option<&str> {
    let mut parts = node.strip_prefix('/')?.split('/');
    let kind = parts.next()?;
    let host = parts.next().filter(|h| !h.is_empty())?;
    let complete =
        parts.next() == Some("tcp") && parts.next()?.parse::<u16>().is_ok() && parts.next() == Some("p2p") && parts.next().is_some();
    (["ip4", "ip6", "dns4", "dns6", "dns"].contains(&kind) && complete).then_some(host)
}

fn url_host(url: &str) -> Option<&str> {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    let authority = rest.split(['/', '?', '#']).next()?;
    // Someone could show another host in front of an @.
    if authority.contains('@') {
        return None;
    }
    let host = match authority.strip_prefix('[') {
        Some(v6) => v6.split(']').next()?,
        None => authority.split(':').next()?,
    };
    (!host.is_empty()).then_some(host)
}

/// Invisible marks, and those that turn text around.
fn hidden(c: char) -> bool {
    c.is_control() || matches!(c, '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
}

impl Invitation {
    pub fn read(text: &str) -> Result<Invitation> {
        let none = || invalid("that isn't an invitation to a private network");
        let text = text.trim();
        if text.len() as u64 > MOST {
            return Err(none());
        }
        let given: serde_json::Value = serde_json::from_str(text).map_err(|_| none())?;
        let form = given["phi_chat_network"].as_u64().ok_or_else(none)?;
        if form != u64::from(FORM) {
            return Err(invalid("this invitation is for a newer version of Hurdling Cats"));
        }
        let damaged = || invalid("this invitation is damaged. Ask for it again");
        let mut it: Invitation = serde_json::from_value(given).map_err(|_| damaged())?;
        it.name = it.name.trim().into();
        let id = (1..=64).contains(&it.id.len()) && it.id.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-');
        let name = (1..=LONGEST_NAME).contains(&it.name.chars().count()) && !it.name.contains(hidden);
        let nodes = !it.entry_nodes.is_empty() && it.entry_nodes.iter().chain([&it.store_node]).all(|n| node_host(n).is_some());
        let network = it.cluster_id > 0 && (1..=1024).contains(&it.shards);
        if id && name && nodes && network && url_host(&it.directory).is_some() && !it.hosts().iter().any(|h| h.contains(hidden)) {
            Ok(it)
        } else {
            Err(damaged())
        }
    }

    pub fn open(path: &Path) -> Result<Invitation> {
        let mut text = String::new();
        // The limit first: it can be any file, and one that never ends.
        let read = std::fs::File::open(path).and_then(|f| f.take(MOST + 1).read_to_string(&mut text));
        match read {
            Ok(_) => Invitation::read(&text),
            Err(e) if e.kind() == std::io::ErrorKind::InvalidData => Err(invalid("that isn't an invitation to a private network")),
            Err(_) => Err(Error::new(Code::Failed, "this file can't be read")),
        }
    }

    pub fn text(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    pub fn hosts(&self) -> Vec<String> {
        let nodes = self.entry_nodes.iter().chain([&self.store_node]).filter_map(|n| node_host(n));
        let mut hosts: Vec<String> = Vec::new();
        for host in nodes.chain(url_host(&self.directory)) {
            if !hosts.iter().any(|h| h == host) {
                hosts.push(host.into());
            }
        }
        hosts
    }

    pub fn preview(&self, known: bool) -> Preview {
        Preview {
            id: self.id.clone(),
            name: self.name.clone(),
            hosts: self.hosts(),
            private_lookups: self.directory.starts_with("https://"),
            known,
            text: self.text(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn whole() -> Value {
        json!({"phi_chat_network": 1, "id": "f00d", "name": "Royer family", "cluster_id": 31234, "shards": 8,
               "entry_nodes": ["/dns4/chat.example.org/tcp/60000/p2p/16Uiu2"], "store_node": "/ip4/203.0.113.10/tcp/60000/p2p/16Uiu2",
               "directory": "http://chat.example.org:8080/secret"})
    }

    #[test]
    fn says_whose_computers_a_network_runs_on() {
        // A message can break it over lines.
        let text = format!("  {}\n", serde_json::to_string_pretty(&whole()).unwrap());
        let it = Invitation::read(&text).unwrap();
        let preview = it.preview(false);
        assert_eq!(
            (preview.name.as_str(), preview.hosts, preview.private_lookups),
            ("Royer family", vec!["chat.example.org".to_string(), "203.0.113.10".into()], false)
        );
        assert!(Invitation::read(&preview.text).unwrap() == it);
    }

    #[test]
    fn refuses_what_is_no_whole_invitation() {
        for (key, value) in [
            ("phi_chat_network", json!(2)),
            ("id", json!("../elsewhere")),
            ("name", json!("  ")),
            ("name", json!("x".repeat(65))),
            ("name", json!("Royer\u{202e}ylimaf")),
            ("cluster_id", json!(0)),
            ("cluster_id", json!(65536)),
            ("shards", json!(0)),
            ("entry_nodes", json!([])),
            ("entry_nodes", json!(["chat.example.org:60000"])),
            ("store_node", json!("")),
            ("directory", json!("file:///etc/passwd")),
            ("directory", json!("http://chat.example.org@203.0.113.66/")),
        ] {
            let mut spoilt = whole();
            spoilt[key] = value.clone();
            assert!(Invitation::read(&spoilt.to_string()).is_err(), "{key}: {value}");
        }
        for text in ["", "{}", "hello", "[1]"] {
            let why = Invitation::read(text).err().unwrap().message;
            assert!(why.contains("isn't an invitation"), "{why}");
        }
    }
}
