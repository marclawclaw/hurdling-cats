//! Discord's REST API: one call at a time to each thing it limits, waiting whenever it says to.

use crate::wire::{Id, Message};
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const DISCORD: &str = "https://discord.com/api/v10";
/// Discord wants bots to name themselves in this form.
const AGENT: &str = "DiscordBot (https://github.com/marclawclaw/hurdling-cats, 0.0.1)";
/// For a person's account. It says what we are, and doesn't pass for Discord's own app.
const PERSONS_AGENT: &str = "HurdlingCats/0.0.1";
const TIMEOUT: Duration = Duration::from_secs(20);
const TRIES: u32 = 4;
/// A person waiting for the answer rather hears about a wait longer than this.
const PATIENCE: Duration = Duration::from_secs(8);

#[derive(Clone, Debug, PartialEq)]
pub enum Fail {
    /// The token is not, or no longer, good.
    Token,
    /// Discord wants us to wait this long.
    Limited(Duration),
    /// The HTTP status, and Discord's own code.
    Refused(u16, u64),
    /// Discord wants a person to prove that they are one, which is done in its own app only.
    Captcha,
    Unreachable,
}

impl Fail {
    pub fn text(&self) -> String {
        match self {
            Fail::Token => "Discord doesn't accept this token.".into(),
            Fail::Limited(wait) => format!("Discord is limiting this account. Try again in {}.", span(*wait)),
            Fail::Refused(_, 50007) => "This person doesn't take messages from this account.".into(),
            Fail::Refused(_, 50001 | 50013) => "This account isn't allowed to do that here.".into(),
            Fail::Refused(_, 40002) => "Discord wants this account verified first. That is done in its own app.".into(),
            Fail::Captcha => "Discord asks for a captcha before this. Do it in Discord's own app.".into(),
            Fail::Refused(status, code) => format!("Discord refused ({status}, code {code})."),
            Fail::Unreachable => "Discord can't be reached.".into(),
        }
    }
}

pub fn span(d: Duration) -> String {
    match d.as_secs_f32().ceil() as u64 {
        s @ 0..120 => format!("{} s", s.max(1)),
        s => format!("{} min", s.div_ceil(60)),
    }
}

pub struct Api {
    base: String,
    token: String,
    /// The token is of a person's account, not a bot's.
    pub person: bool,
    agent: ureq::Agent,
    /// When each limited thing may be asked for again. `""` is everything.
    waits: Mutex<HashMap<String, Instant>>,
    /// Told when Discord makes us wait, and for how long.
    limited: Box<dyn Fn(Duration) + Send + Sync>,
    /// The account was disconnected or its token refused: nothing more is asked. Discord shuts out who goes on.
    ended: AtomicBool,
}

struct Reply {
    status: u16,
    /// Seconds until the limit starts over, if it is used up.
    used_up: Option<f32>,
    retry_after: Option<f32>,
    body: String,
}

impl Api {
    pub fn new(base: &str, token: &str, person: bool, limited: impl Fn(Duration) + Send + Sync + 'static) -> Arc<Api> {
        let name = if person { PERSONS_AGENT } else { AGENT };
        let config =
            ureq::Agent::config_builder().timeout_global(Some(TIMEOUT)).http_status_as_error(false).max_redirects(0).user_agent(name);
        Arc::new(Api {
            base: base.into(),
            token: token.into(),
            person,
            agent: config.build().into(),
            waits: Mutex::default(),
            limited: Box::new(limited),
            ended: AtomicBool::new(false),
        })
    }

    pub fn token(&self) -> &str {
        &self.token
    }

    pub fn end(&self, ended: bool) {
        self.ended.store(ended, Ordering::Relaxed);
    }

    pub async fn get<T: DeserializeOwned>(self: &Arc<Self>, path: &str) -> Result<T, Fail> {
        read(self.call("GET", path, None, false).await?)
    }

    /// One message. Only bots may ask for it by its id; a person's account gets it as part of the history.
    pub async fn message(self: &Arc<Self>, channel: Id, id: Id) -> Result<Message, Fail> {
        if !self.person {
            return self.get(&format!("/channels/{channel}/messages/{id}")).await;
        }
        let near: Vec<Message> = self.get(&format!("/channels/{channel}/messages?around={id}&limit=1")).await?;
        near.into_iter().find(|m| m.id == id).ok_or(Fail::Refused(404, 10008))
    }

    /// For something a person is waiting for: doesn't sit out a long limit.
    pub async fn ask<T: DeserializeOwned>(self: &Arc<Self>, method: &'static str, path: &str, body: Option<Value>) -> Result<T, Fail> {
        read(self.call(method, path, body, true).await?)
    }

    pub async fn send(self: &Arc<Self>, method: &'static str, path: &str, body: Option<Value>) -> Result<Value, Fail> {
        self.call(method, path, body, false).await
    }

    async fn call(self: &Arc<Self>, method: &'static str, path: &str, body: Option<Value>, hurry: bool) -> Result<Value, Fail> {
        let limit = limit_of(method, path);
        // Doing it twice does no harm: Discord knows a message it already has by its nonce.
        let repeatable = method != "POST" || body.as_ref().is_some_and(|b| b.get("enforce_nonce").is_some());
        let mut tries = 0;
        loop {
            if self.ended.load(Ordering::Relaxed) {
                return Err(Fail::Token);
            }
            let until = {
                let waits = self.waits.lock().unwrap();
                waits.get("").max(waits.get(&limit)).copied()
            };
            if let Some(wait) = until.and_then(|t| t.checked_duration_since(Instant::now())) {
                if hurry && wait > PATIENCE {
                    return Err(Fail::Limited(wait));
                }
                tokio::time::sleep(wait).await;
                continue;
            }
            let (api, to, json) = (self.clone(), path.to_owned(), body.as_ref().map(Value::to_string));
            let reply = tokio::task::spawn_blocking(move || api.once(method, &to, json)).await.ok().flatten();
            let wait_for = |key: &str, seconds: f32| {
                let wait = Duration::from_secs_f32(seconds.clamp(0.0, 86_400.0));
                self.waits.lock().unwrap().insert(key.into(), Instant::now() + wait);
                wait
            };
            match reply {
                Some(r) if r.status == 429 => {
                    let told: Value = serde_json::from_str(&r.body).unwrap_or_default();
                    let seconds = told["retry_after"].as_f64().map(|s| s as f32).or(r.retry_after).unwrap_or(5.0);
                    // Without its usual answer it isn't the API that refuses, but the guard before it.
                    let all = told["global"].as_bool().unwrap_or(true);
                    (self.limited)(wait_for(if all { "" } else { &limit }, seconds.max(0.05)));
                }
                Some(r) if r.status < 500 => {
                    if let Some(seconds) = r.used_up {
                        wait_for(&limit, seconds);
                    }
                    let answer: Value = serde_json::from_str(&r.body).unwrap_or_default();
                    let fail = match r.status {
                        200..300 => return Ok(answer),
                        401 => {
                            self.end(true);
                            Fail::Token
                        }
                        _ if answer["captcha_key"].is_array() => Fail::Captcha,
                        status => Fail::Refused(status, answer["code"].as_u64().unwrap_or_default()),
                    };
                    eprintln!("hurdling_cats_discord: refused: {} {fail:?}", without_ids(&limit));
                    return Err(fail);
                }
                _ => {
                    tries += 1;
                    if !repeatable || tries == TRIES || hurry && tries == 2 {
                        return Err(Fail::Unreachable);
                    }
                    tokio::time::sleep(Duration::from_millis(500 << tries)).await;
                }
            }
        }
    }

    fn once(&self, method: &str, path: &str, json: Option<String>) -> Option<Reply> {
        let request = ureq::http::Request::builder()
            .method(method)
            .uri(format!("{}{path}", self.base))
            .header("authorization", if self.person { self.token.clone() } else { format!("Bot {}", self.token) });
        let mut reply = match (json, method) {
            (Some(json), _) => self.agent.run(request.header("content-type", "application/json").body(json).ok()?),
            (None, "GET" | "DELETE") => self.agent.run(request.body(()).ok()?),
            (None, _) => self.agent.run(request.body(String::new()).ok()?),
        }
        .ok()?;
        let header = |name: &str| reply.headers().get(name)?.to_str().ok()?.parse::<f32>().ok();
        let used_up = header("x-ratelimit-reset-after").filter(|_| header("x-ratelimit-remaining") == Some(0.0));
        let retry_after = header("retry-after");
        let status = reply.status().as_u16();
        Some(Reply { status, used_up, retry_after, body: reply.body_mut().read_to_string().ok()? })
    }
}

fn read<T: DeserializeOwned>(value: Value) -> Result<T, Fail> {
    serde_json::from_value(value).map_err(|_| Fail::Unreachable)
}

/// For the log, which says nothing of who or where.
fn without_ids(limit: &str) -> String {
    let part = |p: &str| if p.bytes().any(|b| b.is_ascii_digit()) { "*".to_owned() } else { p.to_owned() };
    limit.split('/').map(part).collect::<Vec<_>>().join("/")
}

/// What Discord counts a call against: the method and path, by channel or server but not by message.
fn limit_of(method: &str, path: &str) -> String {
    let mut out = method.to_owned();
    let path = path.split('?').next().unwrap_or_default();
    let mut before = "";
    for part in path.split('/').skip(1) {
        let minor = part.bytes().all(|b| b.is_ascii_digit()) && !matches!(before, "channels" | "guilds") || before == "reactions";
        out.push('/');
        out.push_str(if minor { "*" } else { part });
        before = part;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_go_by_channel_and_not_by_message() {
        assert_eq!(limit_of("GET", "/channels/12/messages?limit=100"), "GET/channels/12/messages");
        assert_eq!(without_ids("GET/channels/12/messages"), "GET/channels/*/messages");
        assert_eq!(limit_of("PUT", "/channels/12/messages/34/reactions/%F0/@me"), "PUT/channels/12/messages/*/reactions/*/@me");
    }

    #[test]
    fn tls_can_be_set_up() {
        crate::session::tls();
        let _ = Api::new(DISCORD, "x", false, |_| {});
        let rt = tokio::runtime::Runtime::new().unwrap();
        let _in = rt.enter();
        let _ = twilight_gateway::Config::new("x".into(), twilight_gateway::Intents::GUILDS);
    }
}
