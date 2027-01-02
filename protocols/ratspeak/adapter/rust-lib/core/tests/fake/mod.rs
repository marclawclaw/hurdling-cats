//! A node that answers as `ratspeakd` 1.0.3 does, as far as we use it. The tests play the other people.

use hurdling_cats_ratspeak::wire;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    os::unix::net::{UnixListener, UnixStream},
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard},
    thread,
};

pub const ME: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
pub const PIA: &str = "9aa01f933354139349e4590a3d598331";
pub const TOM: &str = "7300000000000000000000000000000b";

#[derive(Clone)]
pub struct Node {
    pub socket: PathBuf,
    state: Arc<Mutex<State>>,
}

#[derive(Default)]
struct State {
    down: bool,
    session: u64,
    name: Option<String>,
    /// The names of people we heard of.
    names: BTreeMap<String, String>,
    contacts: Vec<String>,
    /// As the node answers them, by the other's address.
    letters: BTreeMap<String, Vec<Value>>,
    connections: Vec<(String, String)>,
    local: bool,
    /// What the node calls its network settings.
    network: Value,
    /// Servers that others announced, as the node lists them.
    found: Vec<Value>,
    /// It fails to list them.
    mute: bool,
    clock: f64,
    /// Every call: who asked, what.
    calls: Vec<(String, String)>,
    /// Do the next call of this name, but lose the answer.
    lose: Option<String>,
    /// Before the answer to the next call of this name, a message from Pia arrives.
    during: Option<(String, String)>,
    clients: Vec<UnixStream>,
}

type Reply = Result<Value, (&'static str, String)>;

fn bad(why: &str) -> Reply {
    Err(("bad_request", why.into()))
}

fn hex(text: &str, length: usize) -> bool {
    text.len() == length && text.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f'))
}

impl Node {
    pub fn empty() -> Self {
        let dir = tempfile::tempdir().unwrap().keep();
        let node = Self { socket: dir.join("s"), state: Arc::default() };
        node.state().session = 1;
        node.state().network = json!({ "discover": false, "autojoin": 0, "block_list_sources": ["ab"] });
        let listener = UnixListener::bind(&node.socket).unwrap();
        let served = node.clone();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let node = served.clone();
                thread::spawn(move || node.serve(&stream));
            }
        });
        node
    }

    /// Of somebody who has a name, and a connection that works.
    pub fn new() -> Self {
        let node = Self::empty();
        node.state().name = Some("Alice".into());
        node.state().connections = vec![("mesh.example.org:4242".into(), "up".into())];
        node.knows(PIA, "Pia");
        node
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    pub fn knows(&self, address: &str, name: &str) {
        self.state().names.insert(address.into(), name.into());
        self.tell("contacts_update", json!({}));
    }

    /// Ends every connection, and takes no others while it is `down`.
    pub fn down(&self, down: bool) {
        let mut state = self.state();
        state.down = down;
        for client in state.clients.drain(..) {
            let _ = client.shutdown(std::net::Shutdown::Both);
        }
    }

    pub fn lose(&self, call: &str) {
        self.state().lose = Some(call.into());
    }

    pub fn during(&self, call: &str, text: &str) {
        self.state().during = Some((call.into(), text.into()));
    }

    pub fn calls(&self, name: &str) -> usize {
        self.state().calls.iter().filter(|(_, n)| n == name).count()
    }

    /// A message from somebody, `ago` seconds ago by their clock. Answers its id.
    pub fn arrives(&self, from: &str, text: &str, ago: f64) -> String {
        self.arrives_as(from, json!({ "content": text }), ago)
    }

    pub fn arrives_as(&self, from: &str, more: Value, ago: f64) -> String {
        let id = self.state().put(from, "inbound", "received", more, ago);
        self.tell("lxmf_message", json!({ "source": from }));
        id
    }

    /// As `arrives`, but the node's word of it gets lost.
    pub fn arrives_unnoticed(&self, from: &str, text: &str) {
        self.state().put(from, "inbound", "received", json!({ "content": text }), 0.0);
    }

    pub fn resync(&self) {
        self.broadcast(&json!({ "type": "resync", "reason": "lagged" }));
    }

    /// The other person's client confirms our message, or whatever else happened to it.
    pub fn step(&self, to: &str, text: &str, step: &str) {
        let id = {
            let mut state = self.state();
            let letter = state.letters.get_mut(to).unwrap().iter_mut().find(|l| l["content"] == text).unwrap();
            letter["state"] = step.into();
            letter["retryable"] = (step == "failed").into();
            letter["id"].clone()
        };
        self.tell("lxmf_step", json!({ "msg_id": id, "step": step }));
    }

    pub fn reacts(&self, who: &str, id: &str, emoji: &str) {
        let mut state = self.state();
        let letter = state.letters.get_mut(who).unwrap().iter_mut().find(|l| l["id"] == id).unwrap();
        letter["reactions"].as_array_mut().unwrap().push(json!({ "sender": who, "emoji": emoji, "timestamp": 1.0 }));
        drop(state);
        self.tell("reaction_update", json!({ "message_id": id }));
    }

    pub fn connection(&self, name: &str, state: &str) {
        self.state().connections.iter_mut().find(|c| c.0 == name).unwrap().1 = state.into();
        self.tell("network_status", json!({}));
    }

    /// Somebody announces a server. The node has no word for it.
    pub fn announces(&self, id: &str, address: &str, more: Value) {
        let mut entry = json!({ "id": id, "name": format!("{id}'s"), "kind": "tcp", "status": "available", "address": address, "port": 4242,
                                "joined": false, "connectable": true });
        entry.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        self.state().found.push(entry);
    }

    pub fn mute(&self) {
        self.state().mute = true;
    }

    pub fn network_settings(&self) -> Value {
        self.state().network.clone()
    }

    pub fn has(&self, chat: &str) -> Vec<String> {
        self.state().letters.get(chat).into_iter().flatten().map(|l| l["content"].as_str().unwrap().into()).collect()
    }

    pub fn unread(&self, chat: &str) -> usize {
        self.state().unread(chat)
    }

    pub fn letter(&self, chat: &str, text: &str) -> Value {
        self.state().letters[chat].iter().find(|l| l["content"] == text).unwrap().clone()
    }

    fn tell(&self, name: &str, payload: Value) {
        self.broadcast(&json!({ "type": "event", "name": name, "payload": payload }));
    }

    fn broadcast(&self, message: &Value) {
        let mut state = self.state();
        let mut message = message.clone();
        message["igen"] = state.session.into();
        state.clients.retain(|client| wire::write(client, &message).is_ok());
    }

    fn serve(&self, stream: &UnixStream) {
        let Ok(hello) = wire::read(stream) else { return };
        let kind = hello["client"].as_str().unwrap().to_owned();
        {
            let mut state = self.state();
            if state.down {
                return;
            }
            // Under the lock, so that nothing is told before it.
            let welcome = json!({ "type": "welcome", "igen": state.session, "events": ["lxmf_message"] });
            if wire::write(stream, &welcome).is_err() {
                return;
            }
            // Also so that `down` finds those that don't subscribe.
            state.clients.push(stream.try_clone().unwrap());
        }
        while let Ok(message) = wire::read(stream) {
            if message["type"] != "call" {
                continue;
            }
            let name = message["name"].as_str().unwrap();
            let arrives = {
                let mut state = self.state();
                state.calls.push((kind.clone(), name.into()));
                state.during.take_if(|(call, _)| call == name)
            };
            if let Some((_, text)) = arrives {
                self.arrives_unnoticed(PIA, &text);
            }
            let mut state = self.state();
            let reply = match message["igen"] == state.session {
                true => state.answer(&kind, name, &message["payload"]),
                false => Err(("identity_changed", "The identity changed.".into())),
            };
            if state.lose.take_if(|call| call == name).is_some() {
                let _ = stream.shutdown(std::net::Shutdown::Both);
                return;
            }
            let mut answer = json!({ "type": "reply", "id": message["id"], "igen": state.session });
            match reply {
                Ok(result) => answer["result"] = result,
                Err((code, why)) => answer["error"] = json!({ "code": code, "message": why }),
            }
            if wire::write(stream, &answer).is_err() {
                return;
            }
            if name == "api_setup_restart" {
                state.session += 1;
                drop(state);
                self.broadcast(&json!({ "type": "resync", "reason": "identity_changed" }));
            }
        }
    }
}

impl State {
    fn put(&mut self, chat: &str, direction: &str, state: &str, more: Value, ago: f64) -> String {
        self.clock += 1.0;
        let id = format!("{:064x}", self.clock as u64);
        let mut letter = json!({
            "id": id, "direction": direction, "state": state, "timestamp": 1_700_000_000.0 + self.clock - ago,
            "client_msg_id": null, "title": "", "content": "", "thread": "", "retryable": false, "reply_to_id": "", "reactions": [],
            "image": null, "attachments": null, "audio": null, "game_id": "",
        });
        letter.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        let all = self.letters.entry(chat.into()).or_default();
        all.push(letter);
        all.sort_by(|a, b| a["timestamp"].as_f64().partial_cmp(&b["timestamp"].as_f64()).unwrap());
        id
    }

    fn unread(&self, chat: &str) -> usize {
        self.letters.get(chat).into_iter().flatten().filter(|l| l["state"] == "received").count()
    }

    fn answer(&mut self, kind: &str, name: &str, payload: &Value) -> Reply {
        let args = &payload["args"];
        let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        if self.name.is_none() && !matches!(name, "api_identity" | "api_setup_create" | "api_setup_restart") {
            return Err(("not_ready", "Not set up".into()));
        }
        match name {
            "api_identity" => Ok(json!({ "exists": self.name.is_some(), "display_name": self.name.clone().unwrap_or_default(),
                                         "lxmf_destination": self.name.as_ref().map(|_| ME) })),
            "api_setup_create" if self.name.is_some() => Err(("conflict", "An identity is already set up.".into())),
            "api_setup_create" => {
                self.name = Some(text(&payload["displayName"]));
                Ok(json!({ "ok": true, "error": null, "identity": { "lxmf_hash": ME } }))
            }
            "api_set_display_name" => {
                self.name = Some(text(&args["display_name"]));
                Ok(json!({}))
            }
            "api_network_status" => {
                let item = |(name, state): &(String, String)| {
                    let id = match name.as_str() {
                        "Ruby" | "Diamond" => Some(format!("ratspeak-{}", name.to_lowercase())),
                        "RMAP" => Some("rmap".into()),
                        _ => None,
                    };
                    json!({ "name": name, "state": state, "trouble_code": if state == "down" { "refused" } else { "start" }, "public_server_id": id })
                };
                let up = self.connections.iter().any(|c| c.1 == "up");
                Ok(
                    json!({ "connected": up, "ways": [{ "kind": "local", "items": [] }, { "kind": "tcp", "items": self.connections.iter().map(item).collect::<Vec<_>>() }] }),
                )
            }
            "api_hub_interfaces" => {
                let saved = |(name, _): &(String, String)| match name.split_once(':') {
                    Some((host, port)) => json!({ "name": name, "target_host": host, "target_port": port }),
                    None => json!({ "name": name, "target_host": "named.example.org", "target_port": "1" }),
                };
                let auto = if self.local { json!([{ "name": "local", "enabled": true }]) } else { json!([]) };
                Ok(json!({ "auto": auto, "tcp_client": self.connections.iter().map(saved).collect::<Vec<_>>(), "backbone_client": [] }))
            }
            "enable_auto_interface" | "disable_auto_interface" => {
                self.local = name == "enable_auto_interface";
                Ok(json!({ "status": "queued" }))
            }
            "add_tcp_connection"
            | "remove_tcp_connection"
            | "set_network_settings"
            | "api_discovered_interfaces"
            | "connect_discovered_interface"
            | "join_official_server"
                if kind != "network_app" =>
            {
                Err(("forbidden", "Not for this kind of app.".into()))
            }
            "api_network_settings" => Ok(self.network.clone()),
            "set_network_settings" => {
                self.network = args.clone();
                Ok(args.clone())
            }
            "api_discovered_interfaces" if self.mute => Err(("internal", "No list.".into())),
            "api_discovered_interfaces" => Ok(json!({ "enabled": self.network["discover"], "entries": self.found })),
            "connect_discovered_interface" => match self.found.iter().position(|e| e["id"] == payload["id"]) {
                None => bad("That connection is no longer discovered."),
                Some(at) => {
                    let entry = self.found.remove(at);
                    self.connections.push((text(&entry["name"]), "pending".into()));
                    Ok(json!({}))
                }
            },
            "join_official_server" => match (text(&payload["id"]).as_str(), &payload["acceptLimits"]) {
                ("ratspeak-ruby", _) => {
                    self.connections.push(("Ruby".into(), "pending".into()));
                    Ok(json!({}))
                }
                ("ratspeak-diamond", Value::Bool(true)) => {
                    self.connections.push(("Diamond".into(), "pending".into()));
                    Ok(json!({}))
                }
                _ => bad("Show Diamond's limits before joining it."),
            },
            "add_tcp_connection" => {
                self.connections.push((text(&args["name"]), "pending".into()));
                Ok(json!({}))
            }
            "remove_tcp_connection" => {
                self.connections.retain(|c| payload["name"] != c.0);
                Ok(json!({}))
            }
            "api_lxmf_conversations" => {
                let row = |(hash, all): (&String, &Vec<Value>)| {
                    json!({ "hash": hash, "display_name": self.names.get(hash).cloned().unwrap_or(hash[..12].into()), "thread": "",
                            "last_msg_id": all.last().unwrap()["id"], "unread": self.unread(hash) })
                };
                Ok(self.letters.iter().map(row).collect())
            }
            "api_contacts" => {
                let contact = |hash: &String| json!({ "hash": hash, "display_name": self.names.get(hash).cloned().unwrap_or_default(), "first_seen": 5.0 });
                Ok(self.contacts.iter().map(contact).collect())
            }
            "api_conversation" => {
                let all = self.letters.get(&text(&payload["destHash"])).cloned().unwrap_or_default();
                Ok(all[all.len().saturating_sub(100)..].into())
            }
            "send_lxmf_message" | "send_lxmf_reply" => {
                let (chat, id) = (text(&args["dest_hash"]), text(&args["client_msg_id"]));
                if !id.strip_prefix("out_").is_some_and(|id| hex(id, 32)) {
                    return bad("client_msg_id");
                }
                let known = self.letters.get(&chat).into_iter().flatten().find(|l| l["client_msg_id"] == id).map(|l| l["id"].clone());
                let id = known.unwrap_or_else(|| {
                    let to = args["reply_to_id"].as_str().unwrap_or_default();
                    let more =
                        json!({ "content": args["content"], "client_msg_id": id, "reply_to_id": to, "thread": text(&args["thread"]) });
                    self.put(&chat, "outbound", "routing", more, 0.0).into()
                });
                Ok(json!({ "msg_id": id }))
            }
            "retry_lxmf_message" => {
                let letter = self.letters.values_mut().flatten().find(|l| l["id"] == args["msg_id"]).unwrap();
                if letter["retryable"] != true {
                    return Err(("conflict", "This message can't be sent again.".into()));
                }
                (letter["state"], letter["retryable"]) = ("routing".into(), false.into());
                Ok(json!({}))
            }
            "send_reaction" => {
                let letters = self.letters.get_mut(&text(&args["dest_hash"])).unwrap();
                let letter = letters.iter_mut().find(|l| l["id"] == args["message_id"]).unwrap();
                let all = letter["reactions"].as_array_mut().unwrap();
                all.retain(|r| r["sender"] != ME || r["emoji"] != args["emoji"]);
                if args["action"] == "add" {
                    all.push(json!({ "sender": ME, "emoji": args["emoji"], "timestamp": 1.0 }));
                }
                Ok(json!({}))
            }
            "mark_read" => {
                for letter in self
                    .letters
                    .entry(text(&payload["hash"]))
                    .or_default()
                    .iter_mut()
                    .filter(|l| l["direction"] == "inbound" && l["thread"] == payload["thread"])
                {
                    letter["state"] = "read".into();
                }
                Ok(Value::Null)
            }
            "resolve_lxmf_address" => {
                let input = text(&payload["input"]).to_lowercase();
                if hex(&input, 32) { Ok(json!({ "address": input })) } else { bad("Not a valid LXMF address.") }
            }
            "add_contact" => {
                self.contacts.push(text(&args["hash"]));
                Ok(json!({}))
            }
            "delete_conversation" => {
                self.letters.remove(&text(&payload["hash"]));
                Ok(Value::Null)
            }
            "remove_contact" => {
                self.contacts.retain(|c| payload["hash"] != *c);
                Ok(Value::Null)
            }
            "trigger_announce" | "api_setup_restart" => Ok(Value::Null),
            // Above all `get_conversation`, which marks everything read.
            _ => panic!("the adapter has no business calling {name}"),
        }
    }
}
