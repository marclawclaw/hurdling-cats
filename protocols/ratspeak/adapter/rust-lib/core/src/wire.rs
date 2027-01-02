//! The node's local protocol: frames with JSON in them, over a Unix socket. Ratspeak describes it in docs/host-protocol.md.

use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io::{self, Read as _, Write as _},
    net::Shutdown,
    os::unix::net::UnixStream,
    path::Path,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering::Relaxed},
        mpsc::{Receiver, Sender, SyncSender, channel, sync_channel},
    },
    thread,
    time::Duration,
};

/// The kind of a frame with one JSON message. The other kinds carry files and sound, which we never ask for.
const MESSAGE: u8 = 1;
const LONGEST: usize = 4 << 20;
const GREETING: Duration = Duration::from_secs(10);
/// Longer than the hub waits, which then asks again with the same request.
const ANSWER: Duration = Duration::from_secs(20);

/// As what we ask. The node has no kind for other apps yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// May read and write messages, and little else.
    Messenger,
    /// May also change connections, and hears which servers were found.
    NetworkApp,
}

/// What the node tells by itself.
#[derive(Debug)]
pub enum News {
    Event {
        name: String,
        payload: Value,
    },
    /// Events were missed, or the identity changed. Read everything again.
    Resync,
    /// The connection has ended. Nothing comes after this.
    Gone,
}

#[derive(Debug)]
pub enum Failure {
    Refused {
        code: String,
        message: String,
    },
    /// No answer. What was asked may still have happened.
    Lost,
}

type Reply = Result<Value, Failure>;

pub struct Client {
    stream: UnixStream,
    writing: Mutex<()>,
    shared: Arc<Shared>,
    next: AtomicU64,
}

#[derive(Default)]
struct Shared {
    /// Who waits for the answer to which call, or `None` once there are no more answers.
    waiting: Mutex<Option<HashMap<u64, SyncSender<Reply>>>>,
    /// The identity session, which the node wants to see in every call.
    session: AtomicU64,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn write(mut to: &UnixStream, message: &Value) -> io::Result<()> {
    let body = message.to_string();
    let mut frame = u32::try_from(body.len() + 1).map_err(io::Error::other)?.to_be_bytes().to_vec();
    frame.push(MESSAGE);
    frame.extend(body.as_bytes());
    to.write_all(&frame)
}

/// The next message. Skips frames of other kinds.
pub fn read(mut from: &UnixStream) -> io::Result<Value> {
    loop {
        let mut length = [0; 4];
        from.read_exact(&mut length)?;
        let length = u32::from_be_bytes(length) as usize;
        if !(1..=LONGEST).contains(&length) {
            return Err(io::Error::other("a frame of an impossible length"));
        }
        let mut body = vec![0; length];
        from.read_exact(&mut body)?;
        if body[0] == MESSAGE {
            return serde_json::from_slice(&body[1..]).map_err(io::Error::other);
        }
    }
}

fn refusal(error: &Value) -> Failure {
    let text = |key: &str| error[key].as_str().unwrap_or_default().to_owned();
    Failure::Refused { code: text("code"), message: text("message") }
}

impl Client {
    /// Greets the node. The news start with `subscribe`.
    pub fn connect(socket: &Path, kind: Kind) -> Result<(Self, Receiver<News>), Failure> {
        let lost = |_: io::Error| Failure::Lost;
        let stream = UnixStream::connect(socket).map_err(lost)?;
        stream.set_read_timeout(Some(GREETING)).map_err(lost)?;
        stream.set_write_timeout(Some(ANSWER)).map_err(lost)?;
        let kind = match kind {
            Kind::Messenger => "messenger",
            Kind::NetworkApp => "network_app",
        };
        let hello = json!({ "type": "hello", "protocol": { "major": 1, "minor": 1 }, "app_version": env!("CARGO_PKG_VERSION"), "client": kind,
                            "api": { "min": { "major": 1, "minor": 0 }, "max": { "major": 1, "minor": 1 } } });
        write(&stream, &hello).map_err(lost)?;
        let welcome = read(&stream).map_err(lost)?;
        if welcome["type"] != "welcome" {
            return Err(refusal(&welcome["error"]));
        }
        stream.set_read_timeout(None).map_err(lost)?;
        let shared = Arc::new(Shared { waiting: Mutex::new(Some(HashMap::new())), session: AtomicU64::new(0) });
        shared.heed(&welcome);
        let (tell, news) = channel();
        let (from, theirs) = (stream.try_clone().map_err(lost)?, shared.clone());
        thread::spawn(move || theirs.listen(&from, &tell));
        Ok((Self { stream, writing: Mutex::new(()), shared, next: AtomicU64::new(1) }, news))
    }

    fn send(&self, message: &Value) -> Result<(), Failure> {
        let _writing = locked(&self.writing);
        write(&self.stream, message).map_err(|_| Failure::Lost)
    }

    pub fn subscribe(&self) -> Result<(), Failure> {
        self.send(&json!({ "type": "subscribe" }))
    }

    pub fn call(&self, name: &str, payload: Value) -> Reply {
        let id = self.next.fetch_add(1, Relaxed);
        let (tell, answer) = sync_channel(1);
        locked(&self.shared.waiting).as_mut().ok_or(Failure::Lost)?.insert(id, tell);
        let session = self.shared.session.load(Relaxed);
        let sent = self.send(&json!({ "type": "call", "id": id, "name": name, "payload": payload, "igen": session }));
        let reply = sent.and_then(|()| answer.recv_timeout(ANSWER).unwrap_or(Err(Failure::Lost)));
        if let Some(waiting) = locked(&self.shared.waiting).as_mut() {
            waiting.remove(&id);
        }
        reply
    }

    pub fn close(&self) {
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.close();
    }
}

impl Shared {
    fn heed(&self, message: &Value) {
        if let Some(session) = message["igen"].as_u64() {
            self.session.fetch_max(session, Relaxed);
        }
    }

    fn listen(&self, from: &UnixStream, tell: &Sender<News>) {
        while let Ok(mut message) = read(from) {
            self.heed(&message);
            // Nobody has to listen to the news.
            match message["type"].as_str() {
                Some("reply") => {
                    let id = message["id"].as_u64().unwrap_or_default();
                    let reply = match message.get("error") {
                        Some(error) => Err(refusal(error)),
                        None => Ok(message["result"].take()),
                    };
                    if let Some(waits) = locked(&self.waiting).as_mut().and_then(|w| w.remove(&id)) {
                        let _ = waits.send(reply);
                    }
                }
                Some("event") => {
                    let name = message["name"].as_str().unwrap_or_default().into();
                    let _ = tell.send(News::Event { name, payload: message["payload"].take() });
                }
                Some("resync") => drop(tell.send(News::Resync)),
                _ => {}
            }
        }
        // Whoever still waits hears at once that nothing comes.
        *locked(&self.waiting) = None;
        let _ = tell.send(News::Gone);
    }
}
