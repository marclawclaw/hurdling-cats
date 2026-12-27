//! One Matrix account: its client, its sync, and the timelines being watched. Knows nothing of
//! Logos: changes are reported through a callback, from this module's own threads.

use crate::translate;
use futures_util::StreamExt as _;
use hurdling_cats_interface::Window;
use matrix_sdk::{
    Client, RoomState,
    authentication::matrix::MatrixSession,
    ruma::{OwnedRoomId, RoomId, UserId, events::room::message::RoomMessageEventContent},
    store::RoomLoadSettings,
};
use matrix_sdk_ui::{sync_service::SyncService, timeline::{RoomExt as _, Timeline}};
use std::{collections::HashMap, io::Write as _, os::unix::fs::OpenOptionsExt as _, path::{Path, PathBuf}, sync::Arc};
use tokio::{runtime::Runtime, task::JoinHandle};

type Result<T> = std::result::Result<T, String>;
type OnChange = Arc<dyn Fn(&str) + Send + Sync>;

fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

pub struct Session {
    client: Client,
    sync: SyncService,
    timelines: HashMap<OwnedRoomId, (Arc<Timeline>, JoinHandle<()>)>,
    on_change: OnChange,
    // Last, so what runs on it goes first.
    rt: Runtime,
}

pub struct Conversation {
    pub id: String,
    pub name: String,
    pub encrypted: bool,
    pub invited: bool,
}

impl Session {
    pub fn login(dir: &Path, homeserver: &str, user: &str, password: &str, on_change: OnChange) -> Result<Self> {
        let rt = runtime()?;
        let client = rt.block_on(async {
            let client = client(dir, homeserver).await?;
            client.matrix_auth().login_username(user, password)
                .initial_device_display_name("Hurdling Cats").send().await.map_err(text)?;
            let session = client.matrix_auth().session().ok_or("no session after login")?;
            // The access token is in here; S4 decides what protects it and the store.
            let saved = serde_json::json!({ "homeserver": homeserver, "session": session }).to_string();
            std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600)
                .open(session_file(dir)).and_then(|mut f| f.write_all(saved.as_bytes())).map_err(text)?;
            Ok::<_, String>(client)
        })?;
        Self::start(rt, client, on_change)
    }

    /// The account logged in earlier, if there is one.
    pub fn restore(dir: &Path, on_change: OnChange) -> Result<Option<Self>> {
        let Ok(saved) = std::fs::read(session_file(dir)) else { return Ok(None) };
        let mut saved: serde_json::Value = serde_json::from_slice(&saved).map_err(text)?;
        let session: MatrixSession = serde_json::from_value(saved["session"].take()).map_err(text)?;
        let homeserver = saved["homeserver"].as_str().ok_or("saved session names no homeserver")?;
        let rt = runtime()?;
        let client = rt.block_on(async {
            let client = client(dir, homeserver).await?;
            client.matrix_auth().restore_session(session, RoomLoadSettings::default()).await.map_err(text)?;
            Ok::<_, String>(client)
        })?;
        Self::start(rt, client, on_change).map(Some)
    }

    fn start(rt: Runtime, client: Client, on_change: OnChange) -> Result<Self> {
        let sync = rt.block_on(async {
            let sync = SyncService::builder(client.clone()).build().await.map_err(text)?;
            sync.start().await;
            Ok::<_, String>(sync)
        })?;
        Ok(Self { client, sync, timelines: HashMap::new(), on_change, rt })
    }

    pub fn status(&self) -> String {
        let me = self.client.user_id().map(|u| u.to_string()).unwrap_or_default();
        format!("{me} {:?}", self.sync.state().get())
    }

    pub fn conversations(&self) -> Vec<Conversation> {
        self.rt.block_on(async {
            let mut out = Vec::new();
            for room in self.client.rooms() {
                if !matches!(room.state(), RoomState::Joined | RoomState::Invited) {
                    continue;
                }
                out.push(Conversation {
                    id: room.room_id().to_string(),
                    name: room.display_name().await.map(|n| n.to_string()).unwrap_or_default(),
                    encrypted: room.encryption_state().is_encrypted(),
                    invited: room.state() == RoomState::Invited,
                });
            }
            out
        })
    }

    pub fn open_chat(&self, user: &str) -> Result<String> {
        let user = UserId::parse(user).map_err(text)?;
        self.rt.block_on(self.client.create_dm(&user)).map(|r| r.room_id().to_string()).map_err(text)
    }

    pub fn accept_invite(&self, conversation: &str) -> Result<()> {
        let room = self.room(conversation)?;
        self.rt.block_on(room.join()).map_err(text)
    }

    pub fn window(&mut self, conversation: &str) -> Result<Window> {
        let me = self.client.user_id().ok_or("not logged in")?.to_owned();
        let timeline = self.timeline(conversation)?;
        let items = self.rt.block_on(timeline.items());
        Ok(translate::window(items.iter(), &me))
    }

    /// Queues the message; its row in the window says how far it got.
    pub fn send(&mut self, conversation: &str, message: &str) -> Result<()> {
        let timeline = self.timeline(conversation)?;
        let content = RoomMessageEventContent::text_plain(message);
        self.rt.block_on(timeline.send(content.into())).map(drop).map_err(text)
    }

    fn room(&self, conversation: &str) -> Result<matrix_sdk::Room> {
        let id = RoomId::parse(conversation).map_err(text)?;
        self.client.get_room(&id).ok_or_else(|| "no such conversation".into())
    }

    /// The room's timeline, watched from its first use on.
    fn timeline(&mut self, conversation: &str) -> Result<Arc<Timeline>> {
        let room = self.room(conversation)?;
        if let Some((timeline, _)) = self.timelines.get(room.room_id()) {
            return Ok(timeline.clone());
        }
        let timeline = Arc::new(self.rt.block_on(room.timeline()).map_err(text)?);
        let (watched, id, on_change) = (timeline.clone(), conversation.to_string(), self.on_change.clone());
        let task = self.rt.spawn(async move {
            let (_, mut changes) = watched.subscribe().await;
            while changes.next().await.is_some() {
                on_change(&id);
            }
        });
        self.timelines.insert(room.room_id().to_owned(), (timeline.clone(), task));
        Ok(timeline)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        for (_, (_, task)) in self.timelines.drain() {
            task.abort();
        }
        self.rt.block_on(self.sync.stop());
    }
}

fn runtime() -> Result<Runtime> {
    tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().map_err(text)
}

async fn client(dir: &Path, homeserver: &str) -> Result<Client> {
    Client::builder().homeserver_url(homeserver).sqlite_store(dir.join("store"), None).build().await.map_err(text)
}

fn session_file(dir: &Path) -> PathBuf {
    dir.join("session.json")
}
