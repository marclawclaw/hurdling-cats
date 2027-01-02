//! What the node says, in our types, and what we ask of it.

use crate::{
    interface::{Body, Sent, contract::*},
    servers,
    wire::{Client, Failure},
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

/// The node answers with this many of a conversation's newest messages, and has no way to ask for more.
pub const PAGE: usize = 100;
/// How many servers that others announce to show. The node gives the best first.
const FOUND: usize = 20;
/// To how many of them to stay connected, for somebody who wants that.
const JOINED: u8 = 3;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Me {
    pub address: String,
    pub name: String,
}

/// One connection to a server, as the settings app shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Connection {
    pub name: String,
    pub state: ConnectionState,
    /// Which of `servers::ALL` it is, if any.
    #[serde(skip)]
    pub server: Option<String>,
    /// Where it leads, if that is neither its name nor one of `servers::ALL`. Whoever announced it chose the name.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub address: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionState {
    Up,
    Connecting,
    /// The server can't be reached. The node keeps trying.
    Failing,
}

/// What to do about servers that others announce in the network.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Discovery {
    #[default]
    Off,
    List,
    /// Also connect to a few of them.
    Join,
}

impl Discovery {
    pub fn named(name: &str) -> Result<Self> {
        serde_json::from_value(name.into()).map_err(|_| Error::new(Code::Invalid, "There is no such way to find servers."))
    }
}

/// A server that somebody announced.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Found {
    pub id: String,
    pub name: String,
    pub address: String,
    /// The node connected to it by itself.
    pub joined: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Network {
    /// Over any way, the local network included.
    pub connected: bool,
    pub connections: Vec<Connection>,
    /// Whether others are looked for in the local network.
    pub local: bool,
    pub discovery: Discovery,
    pub found: Vec<Found>,
}

impl Network {
    /// Whether there is a connection to this public server, under whatever name.
    pub fn has(&self, server: &servers::Server) -> bool {
        self.connections.iter().any(|c| c.server.as_deref() == Some(server.id))
    }
}

/// One row of the node's list.
#[derive(Clone, Debug, Deserialize)]
pub struct Row {
    pub hash: String,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub last_msg_id: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Contact {
    pub hash: String,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub first_seen: Option<f64>,
}

/// A message, as we keep it.
#[derive(Clone, Debug, PartialEq)]
pub struct Letter {
    /// The network's name for it, which replies and reactions use.
    pub id: String,
    /// Ours: the one we gave the node with a message that we sent, else `id`.
    pub key: String,
    /// Ratspeak can split the chat with one person into threads. Empty outside of them.
    pub thread: String,
    pub mine: bool,
    pub at_ms: u64,
    pub body: Body,
    pub reply_to: Option<String>,
    /// Emoji, and the address of who reacted.
    pub reactions: Vec<(String, String)>,
    pub sent: Option<Sent>,
    /// Unread, as far as the node knows.
    pub new: bool,
}

#[derive(Deserialize)]
struct Raw {
    id: String,
    direction: String,
    state: String,
    timestamp: f64,
    #[serde(default)]
    client_msg_id: Option<String>,
    #[serde(default)]
    title: String,
    #[serde(default)]
    content: String,
    #[serde(default)]
    thread: String,
    #[serde(default)]
    retryable: bool,
    #[serde(default)]
    reply_to_id: String,
    #[serde(default)]
    reactions: Option<Vec<RawReaction>>,
    #[serde(default)]
    image: Option<File>,
    #[serde(default)]
    attachments: Option<Vec<File>>,
    #[serde(default)]
    audio: Option<Value>,
    #[serde(default)]
    game_id: String,
}

#[derive(Deserialize)]
struct RawReaction {
    sender: String,
    emoji: String,
}

#[derive(Deserialize)]
struct File {
    filename: String,
}

pub fn millis(seconds: f64) -> u64 {
    (seconds * 1000.0).max(0.0) as u64
}

impl From<Raw> for Letter {
    fn from(raw: Raw) -> Self {
        let mine = raw.direction == "outbound";
        Letter {
            mine,
            new: !mine && raw.state != "read",
            at_ms: millis(raw.timestamp),
            sent: mine.then(|| sent(&raw.state, raw.retryable)),
            reply_to: Some(raw.reply_to_id.clone()).filter(|id| !id.is_empty()),
            reactions: raw.reactions.iter().flatten().map(|r| (r.emoji.clone(), r.sender.clone())).collect(),
            key: raw.client_msg_id.clone().filter(|_| mine).unwrap_or_else(|| raw.id.clone()),
            thread: raw.thread.clone(),
            body: body(&raw),
            id: raw.id,
        }
    }
}

fn sent(state: &str, retry: bool) -> Sent {
    match state {
        "delivered" => Sent::Delivered,
        // A propagation node holds it until the other person asks for it.
        "propagated" => Sent::Accepted,
        "sent" | "paper" => Sent::HandedOff,
        "failed" | "cancelled" | "timeout" | "rejected" => Sent::Failed { retry },
        // Looking for a path, opening a link, waiting for a connection, and whatever else comes before it leaves.
        _ => Sent::Queued,
    }
}

fn body(raw: &Raw) -> Body {
    let mut text: Vec<String> = [&raw.title, &raw.content].into_iter().filter(|t| !t.trim().is_empty()).cloned().collect();
    let mut files: Vec<(&str, String)> = raw.image.iter().map(|f| ("image", f.filename.clone())).collect();
    files.extend(raw.attachments.iter().flatten().map(|f| ("file", f.filename.clone())));
    files.extend(raw.audio.iter().map(|_| ("audio", "Voice message".into())));
    match (text.is_empty(), files.as_slice()) {
        (true, [(kind, name)]) => Body::Media { kind: (*kind).into(), name: name.clone(), caption: None, image: None, file: None },
        (true, []) if !raw.game_id.is_empty() => Body::Unsupported("A move in a game. Ratspeak's own app can show it.".into()),
        (true, []) => Body::Unsupported("An empty message".into()),
        _ => {
            text.extend(files.iter().map(|(kind, name)| format!("[{kind}: {name}]")));
            Body::text(text.join("\n\n"))
        }
    }
}

/// A person's own name, or `None` where the node only has the address to show, or a part of it.
pub fn chosen(name: Option<String>, address: &str) -> Option<String> {
    name.map(|n| n.trim().to_owned()).filter(|n| !n.is_empty() && !address.starts_with(n.as_str()))
}

/// For a person to read, and for the UI to know whether asking again helps.
pub fn error(failure: Failure) -> Error {
    match failure {
        Failure::Lost => Error::new(Code::Unavailable, "The Ratspeak node didn't answer."),
        Failure::Refused { code, message } => {
            let code = match code.as_str() {
                "bad_request" => Code::Invalid,
                "conflict" | "not_ready" | "locked" | "send_in_progress" | "service_unavailable" | "database_unavailable" => {
                    Code::Unavailable
                }
                "lxmf_not_initialized" => Code::Unavailable,
                _ => Code::Failed,
            };
            Error::new(code, message)
        }
    }
}

fn ask<T: DeserializeOwned>(node: &Client, name: &str, payload: Value) -> Result<T> {
    let reply = node.call(name, payload).map_err(error)?;
    serde_json::from_value(reply).map_err(|e| Error::new(Code::Failed, format!("The Ratspeak node answered {name} in an unknown way: {e}")))
}

/// Who we are, or `None` before a name was chosen.
pub fn identity(node: &Client) -> Result<Option<Me>> {
    #[derive(Deserialize)]
    struct Identity {
        exists: bool,
        display_name: String,
        lxmf_destination: Option<String>,
    }
    let i: Identity = ask(node, "api_identity", json!({}))?;
    Ok(i.lxmf_destination.filter(|_| i.exists).map(|address| Me { address, name: i.display_name }))
}

pub fn create_identity(node: &Client, name: &str) -> Result<()> {
    #[derive(Deserialize)]
    struct Created {
        ok: bool,
        #[serde(default)]
        error: Option<String>,
    }
    let created: Created = ask(node, "api_setup_create", json!({ "displayName": name }))?;
    if !created.ok {
        return Err(Error::new(Code::Failed, created.error.unwrap_or_else(|| "The Ratspeak node couldn't make an address.".into())));
    }
    ask::<Value>(node, "api_setup_restart", json!({})).map(drop)
}

pub fn rename(node: &Client, name: &str) -> Result<()> {
    ask::<Value>(node, "api_set_display_name", json!({ "args": { "display_name": name } }))?;
    // Others learn of it when it is next announced anyway.
    let _ = node.call("trigger_announce", json!({}));
    Ok(())
}

/// All but what was found, which the node tells only a `NetworkApp`.
pub fn network(node: &Client) -> Result<Network> {
    #[derive(Deserialize)]
    struct Status {
        connected: bool,
        ways: Vec<Way>,
    }
    #[derive(Deserialize)]
    struct Way {
        kind: String,
        items: Vec<Item>,
    }
    #[derive(Deserialize)]
    struct Item {
        name: String,
        state: String,
        #[serde(default)]
        trouble_code: Option<String>,
        #[serde(default)]
        public_server_id: Option<String>,
    }
    #[derive(Deserialize)]
    struct Interfaces {
        /// Present even where this computer has no network to use it on.
        auto: Vec<Value>,
        tcp_client: Vec<Saved>,
        backbone_client: Vec<Saved>,
    }
    #[derive(Deserialize)]
    struct Saved {
        name: String,
        #[serde(default)]
        target_host: String,
        #[serde(default)]
        target_port: String,
    }
    #[derive(Deserialize)]
    struct Settings {
        discover: bool,
        autojoin: u8,
    }
    let status: Status = ask(node, "api_network_status", json!({}))?;
    let interfaces: Interfaces = ask(node, "api_hub_interfaces", json!({}))?;
    let settings: Settings = ask(node, "api_network_settings", json!({}))?;
    let leads_to = |i: &Item| {
        let saved = interfaces.tcp_client.iter().chain(&interfaces.backbone_client).find(|s| s.name == i.name);
        saved.filter(|_| i.public_server_id.is_none()).map(|s| address(&s.target_host, &s.target_port)).filter(|a| *a != i.name)
    };
    let connection = |i: Item| Connection {
        address: leads_to(&i).unwrap_or_default(),
        server: i.public_server_id,
        name: i.name,
        state: match (i.state.as_str(), i.trouble_code.as_deref()) {
            ("up", _) => ConnectionState::Up,
            ("pending", None | Some("start")) => ConnectionState::Connecting,
            _ => ConnectionState::Failing,
        },
    };
    Ok(Network {
        connected: status.connected,
        connections: status.ways.into_iter().filter(|w| w.kind == "tcp").flat_map(|w| w.items).map(connection).collect(),
        local: interfaces.auto.iter().any(|i| i["enabled"] != false),
        discovery: match (settings.discover, settings.autojoin) {
            (false, _) => Discovery::Off,
            (true, 0) => Discovery::List,
            (true, _) => Discovery::Join,
        },
        found: vec![],
    })
}

fn address(host: &str, port: impl std::fmt::Display) -> String {
    if host.contains(':') { format!("[{host}]:{port}") } else { format!("{host}:{port}") }
}

pub fn rows(node: &Client) -> Result<Vec<Row>> {
    ask(node, "api_lxmf_conversations", json!({}))
}

pub fn contacts(node: &Client) -> Result<Vec<Contact>> {
    ask(node, "api_contacts", json!({}))
}

/// The newest messages, oldest first. Unlike `get_conversation`, this leaves them unread.
pub fn letters(node: &Client, chat: &str) -> Result<Vec<Letter>> {
    let raw: Vec<Raw> = ask(node, "api_conversation", json!({ "destHash": chat }))?;
    Ok(raw.into_iter().map(Letter::from).collect())
}

/// Sends a message once, however often this is called with the same `id`: the node remembers it with the message.
pub fn send(node: &Client, chat: &str, text: &str, id: &str, reply: Option<(&Letter, String)>) -> Result<()> {
    let mut args = json!({ "dest_hash": chat, "content": text, "client_msg_id": id });
    let name = match reply {
        None => "send_lxmf_message",
        Some((to, preview)) => {
            args["reply_to_id"] = to.id.clone().into();
            args["reply_to_preview"] = preview.into();
            args["thread"] = to.thread.clone().into();
            "send_lxmf_reply"
        }
    };
    ask::<Value>(node, name, json!({ "args": args })).map(drop)
}

pub fn retry(node: &Client, id: &str) -> Result<()> {
    ask::<Value>(node, "retry_lxmf_message", json!({ "args": { "msg_id": id } })).map(drop)
}

pub fn react(node: &Client, chat: &str, id: &str, emoji: &str, on: bool) -> Result<()> {
    let action = if on { "add" } else { "remove" };
    let args = json!({ "dest_hash": chat, "message_id": id, "emoji": emoji, "action": action });
    ask::<Value>(node, "send_reaction", json!({ "args": args })).map(drop)
}

/// Marks everything in a thread read: the node knows no "up to". The chat itself is the thread without a name.
pub fn mark_read(node: &Client, chat: &str, thread: &str) -> Result<()> {
    ask::<Value>(node, "mark_read", json!({ "hash": chat, "thread": thread })).map(drop)
}

/// The address that a person typed or pasted.
pub fn resolve(node: &Client, typed: &str) -> Result<String> {
    #[derive(Deserialize)]
    struct Resolved {
        address: String,
    }
    ask::<Resolved>(node, "resolve_lxmf_address", json!({ "input": typed })).map(|r| r.address)
}

pub fn add_contact(node: &Client, address: &str) -> Result<()> {
    ask::<Value>(node, "add_contact", json!({ "args": { "hash": address } })).map(drop)
}

/// Deletes the messages here, and forgets the person. They aren't told.
pub fn forget(node: &Client, chat: &str) -> Result<()> {
    ask::<Value>(node, "delete_conversation", json!({ "hash": chat }))?;
    ask::<Value>(node, "remove_contact", json!({ "hash": chat })).map(drop)
}

pub fn use_local_network(node: &Client, on: bool) -> Result<()> {
    ask::<Value>(node, if on { "enable_auto_interface" } else { "disable_auto_interface" }, json!({})).map(drop)
}

/// Only for a client of the kind `NetworkApp`.
pub fn add_connection(node: &Client, name: &str, host: &str, port: u16) -> Result<()> {
    ask::<Value>(node, "add_tcp_connection", json!({ "args": { "name": name, "host": host, "port": port } })).map(drop)
}

/// Only for a client of the kind `NetworkApp`.
pub fn remove_connection(node: &Client, name: &str) -> Result<()> {
    ask::<Value>(node, "remove_tcp_connection", json!({ "name": name })).map(drop)
}

/// Joins one of Ratspeak's own servers. Only for a client of the kind `NetworkApp`.
pub fn join_ratspeaks(node: &Client, id: &str, accept_limits: bool) -> Result<()> {
    ask::<Value>(node, "join_official_server", json!({ "id": id, "acceptLimits": accept_limits })).map(drop)
}

/// Starts the node's network anew, so every connection is gone for a moment. Only for a client of the kind `NetworkApp`.
pub fn discover(node: &Client, how: Discovery) -> Result<()> {
    // The rest of the settings is the node's business.
    let mut settings: Value = ask(node, "api_network_settings", json!({}))?;
    settings["discover"] = (how != Discovery::Off).into();
    settings["autojoin"] = if how == Discovery::Join { JOINED } else { 0 }.into();
    ask::<Value>(node, "set_network_settings", json!({ "args": settings })).map(drop)
}

/// The servers that others announced, and that we can connect to or are connected to because of that. Not those that the
/// person can choose anyway, as their limits are to be seen first. Only for a client of the kind `NetworkApp`.
pub fn found(node: &Client) -> Result<Vec<Found>> {
    #[derive(Deserialize)]
    struct Discovered {
        entries: Vec<Entry>,
    }
    #[derive(Deserialize)]
    struct Entry {
        id: String,
        name: String,
        status: String,
        #[serde(default)]
        address: Option<String>,
        #[serde(default)]
        port: Option<u16>,
        joined: bool,
        connectable: bool,
    }
    let all: Discovered = ask(node, "api_discovered_interfaces", json!({}))?;
    let shown = |e: Entry| {
        let (host, port) = (e.address?, e.port?);
        // Nobody has heard of a stale one for days.
        let useful = e.joined || (e.connectable && e.status != "stale" && servers::at(&host, port).is_none());
        useful.then(|| Found { id: e.id, name: e.name, address: address(&host, port), joined: e.joined })
    };
    let mut found: Vec<Found> = all.entries.into_iter().filter_map(shown).collect();
    // Never cut one that sees the person's IP address.
    found.sort_by_key(|f| !f.joined);
    found.truncate(FOUND);
    Ok(found)
}

/// Stays connected to a found server from now on. Only for a client of the kind `NetworkApp`.
pub fn join_found(node: &Client, id: &str) -> Result<()> {
    ask::<Value>(node, "connect_discovered_interface", json!({ "id": id })).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn letter(more: Value) -> Letter {
        let mut raw = json!({ "id": "aa", "direction": "inbound", "state": "received", "timestamp": 1.5, "title": "", "content": "", "image": null,
                              "attachments": null, "audio": null, "reply_to_id": "", "game_id": "", "client_msg_id": null });
        raw.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        serde_json::from_value::<Raw>(raw).unwrap().into()
    }

    #[test]
    fn nothing_in_a_message_goes_missing_silently() {
        let image = json!({ "filename": "cat.png" });
        assert_eq!(letter(json!({ "title": "News", "content": "Hello" })).body, Body::text("News\n\nHello"));
        assert_eq!(
            letter(json!({ "image": image })).body,
            Body::Media { kind: "image".into(), name: "cat.png".into(), caption: None, image: None, file: None }
        );
        assert_eq!(letter(json!({ "content": "Look", "attachments": [image] })).body, Body::text("Look\n\n[file: cat.png]"));
        assert!(matches!(letter(json!({ "audio": { "mode": 1, "supported": true } })).body, Body::Media { kind, .. } if kind == "audio"));
        assert!(matches!(letter(json!({ "game_id": "chess" })).body, Body::Unsupported(what) if what.contains("game")));
        assert!(matches!(letter(json!({})).body, Body::Unsupported(_)));
    }

    #[test]
    fn says_how_far_a_message_went() {
        let state = |state: &str| letter(json!({ "direction": "outbound", "state": state, "retryable": true })).sent.unwrap();
        for (theirs, ours) in [
            ("waiting", Sent::Queued),
            ("link_establishing", Sent::Queued),
            ("sent", Sent::HandedOff),
            ("propagated", Sent::Accepted),
            ("delivered", Sent::Delivered),
            ("timeout", Sent::Failed { retry: true }),
        ] {
            assert_eq!(state(theirs), ours, "{theirs}");
        }
        assert_eq!(letter(json!({})).sent, None);
    }

    #[test]
    fn an_address_is_no_name() {
        let address = "9aa01f933354139349e4590a3d598331";
        assert_eq!(chosen(Some(" Pia ".into()), address).as_deref(), Some("Pia"));
        for none in [None, Some(""), Some(address), Some("9aa01f933354")] {
            assert_eq!(chosen(none.map(Into::into), address), None);
        }
    }
}
