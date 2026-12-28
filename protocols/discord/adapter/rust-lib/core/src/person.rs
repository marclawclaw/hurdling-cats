//! The gateway for a person's own account. The library only does this for bots: it marks every token as one's.
//!
//! What goes on here isn't in Discord's documentation, but known from what others found out.

use crate::session::{BAD_TOKEN, STEADY, Session, UNREACHABLE};
use crate::wire::Id;
use futures_util::{SinkExt as _, StreamExt as _};
use hurdling_cats_interface::contract::AccountState;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use tokio::time::{interval_at, sleep, timeout};
use tokio_websockets::{ClientBuilder, MaybeTlsStream, Message, WebSocketStream};

type Socket = WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>;

const PATIENCE: Duration = Duration::from_secs(30);
/// Connections in a row that didn't last before the session is given up for a new one.
const TRIES: u32 = 8;

/// Where to go on after the connection is lost.
struct Resume {
    session: String,
    url: String,
}

enum End {
    /// The connection is gone, and the session may not be.
    Lost,
    /// The session is over, and another may be started.
    Over,
    /// There can be no other, and why.
    Final(String),
}

#[derive(Deserialize)]
struct Frame {
    op: u8,
    #[serde(default)]
    s: Option<u64>,
    #[serde(default)]
    t: Option<String>,
    #[serde(default)]
    d: Value,
}

/// Asks to be told what happens in a server while it is looked at. For large ones Discord otherwise only tells
/// that there is something new.
fn watching(guilds: &[Id]) -> Value {
    let more = json!({ "typing": false, "activities": false, "threads": true });
    let all: serde_json::Map<String, Value> = guilds.iter().map(|g| (g.to_string(), more.clone())).collect();
    json!({ "op": 37, "d": { "subscriptions": all } })
}

fn identify(token: &str) -> Value {
    let properties = json!({ "os": std::env::consts::OS, "browser": "Hurdling Cats", "device": "Hurdling Cats" });
    json!({ "op": 2, "d": { "token": token, "properties": properties, "compress": false } })
}

impl Session {
    /// Follows a gateway session until it is over. Answers why if there can be no other.
    pub(crate) async fn listen_as_person(self: &Arc<Self>, url: String) -> Option<String> {
        let (tell, mut asks) = mpsc::unbounded_channel();
        self.asks_go_to(tell);
        let mut resume: Option<Resume> = None;
        let mut seq = None;
        let mut failures = 0;
        loop {
            let to = resume.as_ref().map_or(&url, |r| &r.url).trim_end_matches('/').to_owned();
            let began = Instant::now();
            let end = match timeout(PATIENCE, connect(&to)).await {
                Ok(Some(socket)) => self.converse(socket, &mut resume, &mut seq, &mut asks).await,
                _ => End::Lost,
            };
            match end {
                End::Final(why) => return Some(why),
                End::Over => return None,
                End::Lost if resume.is_none() => return None,
                End::Lost => {
                    failures = if began.elapsed() < STEADY { failures + 1 } else { 0 };
                    if failures >= TRIES {
                        return None;
                    }
                    self.set_state(if failures > 1 { AccountState::Offline(UNREACHABLE.into()) } else { AccountState::Connecting });
                    if failures > 0 {
                        sleep(Duration::from_secs(1 << (failures - 1).min(6))).await;
                    }
                }
            }
        }
    }

    async fn converse(
        self: &Arc<Self>,
        mut socket: Socket,
        resume: &mut Option<Resume>,
        seq: &mut Option<u64>,
        asks: &mut mpsc::UnboundedReceiver<Id>,
    ) -> End {
        let Ok(Some(hello)) = timeout(PATIENCE, next(&mut socket)).await else { return End::Lost };
        let every = match hello {
            Ok(f) if f.op == 10 => Duration::from_millis(f.d["heartbeat_interval"].as_u64().unwrap_or(41_250).max(100)),
            Ok(_) => return End::Lost,
            Err(end) => return end,
        };
        let token = self.api.token();
        let first = match resume {
            Some(r) => json!({ "op": 6, "d": { "token": token, "session_id": r.session, "seq": seq } }),
            None => identify(token),
        };
        if !say(&mut socket, first).await {
            return End::Lost;
        }
        let mut beat = interval_at(tokio::time::Instant::now() + every / 2, every);
        let mut answered = true;
        // Nothing may be asked before the session stands.
        let mut live = false;
        loop {
            let frame = tokio::select! {
                _ = beat.tick() => {
                    if !std::mem::take(&mut answered) || !say(&mut socket, json!({ "op": 1, "d": seq })).await {
                        return End::Lost;
                    }
                    continue;
                }
                Some(guild) = asks.recv(), if live => {
                    if !say(&mut socket, watching(&[guild])).await {
                        return End::Lost;
                    }
                    continue;
                }
                frame = next(&mut socket) => frame,
            };
            let frame = match frame {
                Some(Ok(f)) => f,
                Some(Err(end)) => return end,
                None => return End::Lost,
            };
            match frame.op {
                0 => {
                    *seq = frame.s.or(*seq);
                    let Some(name) = frame.t else { continue };
                    if name == "READY" {
                        let text = |name: &str| frame.d[name].as_str().map(String::from);
                        *resume = text("session_id").zip(text("resume_gateway_url")).map(|(session, url)| Resume { session, url });
                    }
                    if name == "RESUMED" {
                        // What was asked last may have been lost with the connection.
                        while asks.try_recv().is_ok() {}
                        let all = self.watched();
                        if !all.is_empty() && !say(&mut socket, watching(&all)).await {
                            return End::Lost;
                        }
                    }
                    live |= matches!(name.as_str(), "READY" | "RESUMED");
                    self.told_of(&name, frame.d);
                }
                1 => {
                    if !say(&mut socket, json!({ "op": 1, "d": seq })).await {
                        return End::Lost;
                    }
                }
                7 => return End::Lost,
                9 if frame.d == true => return End::Lost,
                9 => return End::Over,
                11 => answered = true,
                _ => {}
            }
        }
    }
}

async fn connect(url: &str) -> Option<Socket> {
    let builder = ClientBuilder::new().uri(&format!("{url}/?v=10&encoding=json")).ok()?;
    Some(builder.connect().await.ok()?.0)
}

async fn say(socket: &mut Socket, what: Value) -> bool {
    matches!(timeout(PATIENCE, socket.send(Message::text(what.to_string()))).await, Ok(Ok(())))
}

/// The next thing the gateway says, or how it closed. What can't be read is passed over.
async fn next(socket: &mut Socket) -> Option<Result<Frame, End>> {
    loop {
        let message = socket.next().await?.ok()?;
        if let Some((code, _)) = message.as_close() {
            return Some(Err(match u16::from(code) {
                4004 => End::Final(BAD_TOKEN.into()),
                4015 => End::Final("This account is signed in to Discord in too many places. Close some, then try again.".into()),
                code @ 4010..=4014 => End::Final(format!("Discord ended the connection (code {code}).")),
                4003 | 4007 | 4009 => End::Over,
                _ => End::Lost,
            }));
        }
        if let Some(frame) = message.as_text().and_then(|t| serde_json::from_str(t).ok()) {
            return Some(Ok(frame));
        }
    }
}
