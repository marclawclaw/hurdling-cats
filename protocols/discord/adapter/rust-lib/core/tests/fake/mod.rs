//! A small Discord on localhost: its REST API and its gateway, as far as the adapter uses them.

use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tungstenite::{Message as Frame, WebSocket, protocol::CloseFrame};

pub const TOKEN: &str = "MTIzNDU2Nzg5.GabcdE.abcdefghijklmnopqrstuvwxyz0123456789";
pub const BOT: &str = "900000000000000001";
pub const ANN: &str = "900000000000000002";
pub const GUILD: &str = "800000000000000001";
const EPOCH_MS: u64 = 1_420_070_400_000;

/// VIEW, READ_HISTORY, SEND, SEND_IN_THREADS, CREATE_PUBLIC_THREADS, ADD_REACTIONS.
pub const USUAL: u64 = 1 << 10 | 1 << 16 | 1 << 11 | 1 << 38 | 1 << 35 | 1 << 6;

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as u64
}

pub fn ann() -> Value {
    json!({ "id": ANN, "username": "ann", "global_name": "Ann", "discriminator": "0" })
}

/// The person whose own account it is, and a stranger who shares a server.
pub fn zoe() -> Value {
    json!({ "id": BOT, "username": "zoe", "global_name": "Zoe", "discriminator": "0" })
}

pub fn bot() -> Value {
    json!({ "id": BOT, "username": "hurdler", "discriminator": "0042", "global_name": null, "bot": true })
}

#[derive(Default)]
pub struct Held {
    pub channels: BTreeMap<String, Value>,
    pub messages: HashMap<String, Vec<Value>>,
    pub archived: HashMap<String, Vec<String>>,
    pub everyone: u64,
    /// The token is a person's own, and everything goes as it does for them.
    pub person: bool,
    /// Leave the account's roles out of what is told of a server.
    pub coy: bool,
    pub unfriended: bool,
    pub read_state: Vec<Value>,
    /// What the gateway was asked to tell more of.
    pub watched: Vec<Value>,
    /// Every event since the start. Its place in the list, from 1, is its sequence number.
    log: Vec<Value>,
    /// Bumped to cut every gateway connection.
    cut: u64,
    /// Where a session that is still good began.
    session: Option<String>,
    pub identified: u32,
    pub resumed: u32,
    /// Close the gateway with this code after identifying.
    pub close: Option<u16>,
    pub starts_left: u32,
    /// Close the gateway with this code when it is asked to resume.
    pub close_resume: Option<u16>,
    /// The token was reset.
    pub revoked: bool,
    /// When the bot's timeout ends.
    pub timeout: Option<String>,
    /// Say with the next answer that its limit is used up for so many seconds.
    pub used_up: Option<f32>,
    /// Answer the next requests whose method and path begin so with a status and a body.
    pub answers: Vec<(String, u16, Value)>,
    /// Do what the next POST asks for, and never say so.
    pub swallow: bool,
    pub requests: Vec<(Instant, String, Value)>,
    last_id: u64,
}

impl Held {
    pub fn id_at(&mut self, ms: u64) -> String {
        self.last_id += 1;
        (((ms - EPOCH_MS) << 22) + self.last_id).to_string()
    }

    pub fn event(&mut self, name: &str, d: Value) {
        let s = self.log.len() + 1;
        self.log.push(json!({ "op": 0, "s": s, "t": name, "d": d }));
    }

    pub fn channel(&mut self, id: &str, kind: u8, name: &str, more: Value) {
        let mut c = json!({ "id": id, "type": kind, "name": name, "guild_id": GUILD, "position": 0, "last_message_id": null, "permission_overwrites": [] });
        c.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        self.channels.insert(id.into(), c);
    }

    /// Puts a message in a channel, and tells of it if `live`.
    pub fn post(&mut self, channel: &str, author: Value, ms: u64, live: bool, more: Value) -> String {
        let id = more["id"].as_str().map(String::from).unwrap_or_else(|| self.id_at(ms));
        let mut m = json!({
            "id": id, "channel_id": channel, "author": author, "content": "", "type": 0, "attachments": [], "embeds": [],
            "mentions": [], "mention_roles": [], "mention_everyone": false, "pinned": false, "tts": false,
            "timestamp": "2026-01-01T00:00:00.000000+00:00", "edited_timestamp": null, "components": [],
        });
        m.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        let c = self.channels.get_mut(channel).expect("a channel");
        c["last_message_id"] = json!(id);
        if c["type"].as_u64() >= Some(10) && id != channel {
            c["message_count"] = json!(c["message_count"].as_u64().unwrap_or(0) + 1);
        }
        if let Some(guild) = c["guild_id"].as_str() {
            m["guild_id"] = json!(guild);
            m["member"] = json!({ "nick": null, "roles": [] });
        }
        self.messages.entry(channel.into()).or_default().push(m.clone());
        if live {
            self.event("MESSAGE_CREATE", m);
        }
        id
    }

    pub fn says(&mut self, channel: &str, text: &str) -> String {
        self.post(channel, ann(), now_ms(), true, json!({ "content": text }))
    }

    pub fn find(&mut self, channel: &str, id: &str) -> Option<&mut Value> {
        self.messages.get_mut(channel)?.iter_mut().find(|m| m["id"] == id)
    }

    pub fn guild(&self) -> Value {
        let (threads, channels): (Vec<Value>, Vec<Value>) = self
            .channels
            .values()
            .filter(|c| c["guild_id"] == GUILD)
            .cloned()
            .partition(|c| c["type"].as_u64() >= Some(10) && c["type"].as_u64() <= Some(12));
        let channels: Vec<Value> = channels
            .into_iter()
            .map(|mut c| {
                // Discord leaves this out here, and tells next to nothing of channels the bot can't see.
                c.as_object_mut().unwrap().remove("guild_id");
                let denied = |o: &Value| o["id"] == GUILD && o["deny"].as_str().unwrap().parse::<u64>().unwrap() & 1 << 10 != 0;
                if c["permission_overwrites"].as_array().unwrap().iter().any(denied) {
                    (c["name"], c["flags"], c["last_message_id"]) = (json!("___hidden___"), json!(1 << 17), Value::Null);
                }
                c
            })
            .collect();
        let threads: Vec<Value> = threads.into_iter().filter(|t| t["thread_metadata"]["archived"] != true).collect();
        json!({
            "id": GUILD, "name": "Cat club", "owner_id": ANN, "joined_at": "2020-01-01T00:00:00.000000+00:00",
            "roles": [
                { "id": GUILD, "name": "@everyone", "permissions": self.everyone.to_string() },
                { "id": "700000000000000001", "name": "herders", "permissions": "0" },
            ],
            "members": if self.coy { vec![] } else { vec![self.myself()] },
            "channels": channels, "threads": threads,
        })
    }

    pub fn me(&self) -> Value {
        if self.person { zoe() } else { bot() }
    }

    fn myself(&self) -> Value {
        json!({ "user": self.me(), "nick": "Hurdler", "roles": ["700000000000000001"], "communication_disabled_until": self.timeout })
    }

    pub fn asked(&self, what: &str) -> usize {
        self.requests.iter().filter(|(_, r, _)| r.starts_with(what)).count()
    }
}

#[derive(Clone)]
pub struct Fake {
    held: Arc<Mutex<Held>>,
    pub base: String,
}

impl Fake {
    pub fn start() -> Fake {
        let (http, ws) = (TcpListener::bind("127.0.0.1:0").unwrap(), TcpListener::bind("127.0.0.1:0").unwrap());
        let base = format!("http://{}", http.local_addr().unwrap());
        let gateway = format!("ws://{}", ws.local_addr().unwrap());
        let held = Held { everyone: USUAL, starts_left: 1000, ..Held::default() };
        let fake = Fake { held: Arc::new(Mutex::new(held)), base };
        let (f, url) = (fake.clone(), gateway.clone());
        std::thread::spawn(move || {
            for c in http.incoming().flatten() {
                let (f, url) = (f.clone(), url.clone());
                std::thread::spawn(move || f.answer(c, &url));
            }
        });
        let f = fake.clone();
        std::thread::spawn(move || {
            for c in ws.incoming().flatten() {
                let (f, url) = (f.clone(), gateway.clone());
                std::thread::spawn(move || f.gateway(c, &url));
            }
        });
        fake
    }

    pub fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap()
    }

    /// Cuts the connection. A session that isn't `kept` can't be resumed.
    pub fn cut(&self, kept: bool) {
        let mut h = self.held();
        h.cut += 1;
        if !kept {
            h.session = None;
        }
    }

    fn gateway(&self, c: TcpStream, url: &str) -> Option<()> {
        let mut ws = tungstenite::accept(c).ok()?;
        ws.get_ref().set_read_timeout(Some(Duration::from_millis(5))).unwrap();
        let say = |ws: &mut WebSocket<TcpStream>, v: Value| ws.send(Frame::text(v.to_string())).ok();
        say(&mut ws, json!({ "op": 10, "d": { "heartbeat_interval": 300 } }))?;
        let started = self.held().cut;
        let mut told: Option<usize> = None;
        loop {
            match ws.read() {
                Ok(Frame::Text(t)) => {
                    let v: Value = serde_json::from_str(&t).unwrap();
                    match v["op"].as_u64().unwrap() {
                        1 => say(&mut ws, json!({ "op": 11 }))?,
                        2 => {
                            let mut h = self.held();
                            h.identified += 1;
                            let expected = if h.person { TOKEN.into() } else { format!("Bot {TOKEN}") };
                            let code = if h.revoked || v["d"]["token"] != expected { Some(4004) } else { h.close };
                            // A person's account asks for no intents, and says honestly what it is.
                            assert_eq!(h.person, v["d"]["intents"].is_null());
                            assert!(!h.person || v["d"]["properties"]["browser"] == "Hurdling Cats");
                            if let Some(code) = code {
                                ws.close(Some(CloseFrame { code: code.into(), reason: "".into() })).ok()?;
                                while ws.read().is_ok() {}
                                return None;
                            }
                            let session = format!("s{}", h.identified);
                            h.session = Some(session.clone());
                            told = Some(h.log.len());
                            if h.person {
                                let mut guild = h.guild();
                                let name = guild["name"].take();
                                guild["properties"] = json!({ "id": GUILD, "name": name, "owner_id": guild["owner_id"].take() });
                                let chats: Vec<Value> = h.channels.values().filter(|c| c["guild_id"].is_null()).cloned().collect();
                                let ready = json!({ "v": 10, "user": zoe(), "session_id": session, "resume_gateway_url": url,
                                    "guilds": ["odd", guild, { "id": "800000000000000009", "unavailable": true }], "private_channels": chats,
                                    "read_state": h.read_state, "relationships": [{ "id": ANN, "type": if h.unfriended { 2 } else { 1 }, "user": ann() }, { "odd": true }] });
                                h.event("READY", ready);
                                continue;
                            }
                            h.event("READY", json!({ "v": 10, "user": bot(), "session_id": session, "resume_gateway_url": url,
                                "guilds": [{ "id": GUILD, "unavailable": true }], "application": { "id": "600000000000000001", "flags": 0 } }));
                            let guild = h.guild();
                            h.event("GUILD_CREATE", guild);
                        }
                        6 => {
                            let mut h = self.held();
                            if let Some(code) = h.close_resume {
                                ws.close(Some(CloseFrame { code: code.into(), reason: "".into() })).ok()?;
                                while ws.read().is_ok() {}
                                return None;
                            }
                            if h.session.is_none() || v["d"]["session_id"] != *h.session.as_ref().unwrap() {
                                drop(h);
                                say(&mut ws, json!({ "op": 9, "d": false }))?;
                                continue;
                            }
                            h.resumed += 1;
                            told = Some(v["d"]["seq"].as_u64().unwrap() as usize);
                            h.event("RESUMED", json!({}));
                        }
                        37 => self.held().watched.push(v["d"]["subscriptions"].clone()),
                        _ => {}
                    }
                }
                Ok(_) => {}
                Err(tungstenite::Error::Io(e)) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
                Err(_) => return None,
            }
            let events = {
                let h = self.held();
                if h.cut != started {
                    return None;
                }
                told.map(|n| h.log[n..].to_vec()).unwrap_or_default()
            };
            for e in events {
                told = told.map(|n| n + 1);
                say(&mut ws, e)?;
            }
        }
    }

    fn answer(&self, mut c: TcpStream, gateway: &str) -> Option<()> {
        let mut head = Vec::new();
        let mut byte = [0];
        while !head.ends_with(b"\r\n\r\n") {
            c.read_exact(&mut byte).ok()?;
            head.push(byte[0]);
        }
        let head = String::from_utf8(head).unwrap();
        let length: Option<usize> = head.to_lowercase().lines().find_map(|l| l.strip_prefix("content-length: ")?.parse().ok());
        let mut body = vec![0; length.unwrap_or(0)];
        c.read_exact(&mut body).ok()?;
        let body: Value = serde_json::from_slice(&body).unwrap_or_default();
        let mut line = head.lines().next()?.split(' ');
        let (method, path) = (line.next()?.to_owned(), line.next()?.to_owned());
        let mut h = self.held();
        let kind = if h.person { "" } else { "Bot " };
        let authorized = head.contains(&format!("authorization: {kind}{TOKEN}\r\n"));
        h.requests.push((Instant::now(), format!("{method} {path}"), body.clone()));
        let canned = h.answers.iter().position(|(p, ..)| format!("{method} {path}").starts_with(p.as_str()));
        let (status, reply) = match canned.map(|i| h.answers.remove(i)) {
            Some((_, status, reply)) => (status, reply),
            None if matches!(method.as_str(), "POST" | "PUT" | "PATCH") && length.is_none() => (411, Value::Null),
            None if h.revoked || !authorized => (401, json!({ "message": "401: Unauthorized", "code": 0 })),
            None => rest(&mut h, &method, &path, body, gateway).unwrap_or((404, json!({ "message": "Unknown", "code": 10003 }))),
        };
        if method == "POST" && std::mem::take(&mut h.swallow) {
            return None;
        }
        let limit =
            h.used_up.take().map(|s| format!("x-ratelimit-remaining: 0\r\nx-ratelimit-reset-after: {s:.3}\r\n")).unwrap_or_default();
        drop(h);
        let text = if status == 204 { String::new() } else { reply.to_string() };
        write!(
            c,
            "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\n{limit}content-length: {}\r\nconnection: close\r\n\r\n{text}",
            text.len()
        )
        .ok()
    }
}

/// A message as the REST API gives it: without what only the gateway adds, and with the thread it has.
fn over_http(h: &Held, m: &Value) -> Value {
    let mut m = m.clone();
    for field in ["guild_id", "member"] {
        m.as_object_mut().unwrap().remove(field);
    }
    let thread = h.channels.get(m["id"].as_str().unwrap()).filter(|_| m["id"] != m["channel_id"]);
    if let Some(t) = thread {
        m["thread"] = t.clone();
    }
    m
}

/// What Discord takes as a message's text, and never a way to notify everyone.
fn check(message: &Value) -> bool {
    assert_eq!(message["allowed_mentions"], json!({ "parse": ["users"], "replied_user": true }));
    message["content"].as_str().is_some_and(|t| !t.trim().is_empty() && t.chars().count() <= 2000)
}

fn rest(h: &mut Held, method: &str, path: &str, body: Value, gateway: &str) -> Option<(u16, Value)> {
    let (path, query) = path.split_once('?').unwrap_or((path, ""));
    let arg = |name: &str| query.split('&').find_map(|p| p.strip_prefix(name)?.strip_prefix('=')).map(String::from);
    let parts: Vec<&str> = path.split('/').skip(1).collect();
    let ok = |v: Value| Some((200, v));
    match (method, &parts[..]) {
        ("GET", ["users", "@me"]) => ok(h.me()),
        // What Discord lets only bots do.
        ("GET", ["applications", "@me"] | ["gateway", "bot"] | ["channels", _, "messages", _]) if h.person => {
            Some((403, json!({ "code": 20002, "message": "Only bots can use this endpoint" })))
        }
        ("GET", ["gateway"]) if h.person => ok(json!({ "url": gateway })),
        ("GET", ["users", "@me", "guilds", GUILD, "member"]) if h.person => ok(h.myself()),
        ("POST", ["channels", c, "messages", m, "ack"]) if h.person => {
            h.event("MESSAGE_ACK", json!({ "channel_id": c, "message_id": m, "version": 3 }));
            ok(json!({ "token": null }))
        }
        ("GET", ["applications", "@me"]) => ok(json!({ "id": "600000000000000001" })),
        ("GET", ["gateway", "bot"]) => ok(json!({ "url": gateway, "shards": 1,
            "session_start_limit": { "total": 1000, "remaining": h.starts_left, "reset_after": 60_000, "max_concurrency": 1 } })),
        ("POST", ["users", "@me", "channels"]) => {
            let id = h.id_at(now_ms());
            let c = json!({ "id": id, "type": 1, "last_message_id": null, "recipients": [ann()] });
            assert!(if h.person { body["recipients"] == json!([ANN]) } else { body["recipient_id"] == ANN });
            h.channels.insert(id, c.clone());
            ok(c)
        }
        ("GET", ["channels", c]) => ok(h.channels.get(*c)?.clone()),
        ("DELETE", ["channels", c]) => ok(h.channels.remove(*c)?),
        ("GET", ["channels", c, "messages"]) => {
            h.channels.get(*c)?;
            if let Some(id) = arg("around") {
                let m = h.find(c, &id).cloned();
                return ok(m.iter().map(|m| over_http(h, m)).collect());
            }
            let before = arg("before").map_or(u64::MAX, |b| b.parse().unwrap());
            let limit = arg("limit").unwrap().parse().unwrap();
            let all = h.messages.get(*c).cloned().unwrap_or_default();
            let mut older: Vec<Value> = all.into_iter().filter(|m| m["id"].as_str().unwrap().parse::<u64>().unwrap() < before).collect();
            older.sort_by_key(|m| std::cmp::Reverse(m["id"].as_str().unwrap().parse::<u64>().unwrap()));
            older.truncate(limit);
            // Nobody is told the nonce later on.
            ok(older
                .iter()
                .map(|m| {
                    let mut m = over_http(h, m);
                    m.as_object_mut().unwrap().remove("nonce");
                    m
                })
                .collect())
        }
        ("POST", ["channels", c, "messages"]) => {
            if !check(&body) || body["nonce"].as_str().is_some_and(|n| n.len() > 25) {
                return Some((400, json!({ "code": 50035 })));
            }
            let same = |m: &&Value| body["enforce_nonce"] == true && m["nonce"].is_string() && m["nonce"] == body["nonce"];
            if let Some(old) = h.messages.get(*c).into_iter().flatten().find(same) {
                return ok(over_http(h, old));
            }
            let mut more = json!({ "content": body["content"], "nonce": body["nonce"] });
            if let Some(to) = body["message_reference"]["message_id"].as_str() {
                more["type"] = json!(19);
                more["message_reference"] = json!({ "message_id": to, "channel_id": c });
                more["referenced_message"] = h.find(c, to).map_or(Value::Null, |m| m.clone());
            }
            let me = h.me();
            let id = h.post(c, me, now_ms(), true, more);
            let m = h.find(c, &id)?.clone();
            ok(over_http(h, &m))
        }
        ("GET", ["channels", c, "messages", m]) => {
            let m = h.find(c, m)?.clone();
            ok(over_http(h, &m))
        }
        ("PATCH", ["channels", c, "messages", m]) => {
            if !check(&body) {
                return Some((400, json!({ "code": 50035 })));
            }
            let m = h.find(c, m)?;
            m["content"] = body["content"].clone();
            m["edited_timestamp"] = json!("2026-01-01T00:00:00.000000+00:00");
            let mut told = m.clone();
            told.as_object_mut().unwrap().remove("reactions");
            h.event("MESSAGE_UPDATE", told.clone());
            ok(over_http(h, &told))
        }
        ("DELETE", ["channels", c, "messages", m]) => {
            h.find(c, m)?;
            h.messages.get_mut(*c)?.retain(|x| x["id"] != **m);
            h.event("MESSAGE_DELETE", json!({ "id": m, "channel_id": c, "guild_id": GUILD }));
            Some((204, Value::Null))
        }
        (_, ["channels", c, "messages", m, "reactions", e, "@me"]) => {
            h.find(c, m)?;
            let name = if *e == "%F0%9F%91%8D" { json!({ "id": null, "name": "👍" }) } else { json!({ "id": "55", "name": "cat" }) };
            let what = if method == "PUT" { "MESSAGE_REACTION_ADD" } else { "MESSAGE_REACTION_REMOVE" };
            h.event(what, json!({ "user_id": BOT, "channel_id": c, "message_id": m, "emoji": name }));
            Some((204, Value::Null))
        }
        ("POST", ["channels", c, "messages", m, "threads"]) => {
            h.find(c, m)?;
            if h.channels.contains_key(*m) {
                return Some((400, json!({ "code": 160004, "message": "A thread has already been created for this message" })));
            }
            thread(h, c, m, body["name"].as_str()?, 11);
            ok(h.channels[*m].clone())
        }
        ("POST", ["channels", c, "threads"]) => {
            if !check(&body["message"]) {
                return Some((400, json!({ "code": 50035 })));
            }
            let id = h.id_at(now_ms());
            thread(h, c, &id, body["name"].as_str()?, 11);
            let me = h.me();
            h.post(&id, me, 0, true, json!({ "id": id, "content": body["message"]["content"] }));
            let mut post = h.channels[&id].clone();
            let first = h.find(&id, &id)?.clone();
            post["message"] = over_http(h, &first);
            Some((201, post))
        }
        ("GET", ["channels", c, "threads", "archived", "public"]) => {
            let all: Vec<Value> = h.archived.get(*c).into_iter().flatten().map(|t| h.channels[t].clone()).collect();
            let from = arg("before").map_or(0, |b| {
                all.iter().position(|t| t["thread_metadata"]["archive_timestamp"].as_str().unwrap().replace('+', "%2B") == b).unwrap() + 1
            });
            let page: Vec<Value> = all[from..].iter().take(3).cloned().collect();
            ok(json!({ "has_more": from + page.len() < all.len(), "threads": page, "members": [] }))
        }
        _ => None,
    }
}

pub fn thread(h: &mut Held, parent: &str, id: &str, name: &str, kind: u8) {
    h.channel(id, kind, name, json!({ "parent_id": parent, "message_count": 0, "thread_metadata": { "archived": false, "locked": false, "archive_timestamp": "2026-01-01T00:00:00+00:00" } }));
    let c = h.channels[id].clone();
    h.event("THREAD_CREATE", c);
}
