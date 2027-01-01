//! A logged-in account: its sync, its list of conversations, and the timelines someone has opened.
//! Everything the provider's calls answer is held here in memory; tasks keep it up to date.

use crate::{
    Events,
    adapter::server_error,
    interface::{contract::*, *},
    spaces::{self, Joinable, Spaces},
    translate::{self, Keys, Rights},
    verify::Current,
};
use base64::{Engine as _, prelude::BASE64_STANDARD};
use eyeball_im::Vector;
use futures_util::{StreamExt as _, stream};
use matrix_sdk::{
    Client, EncryptionState, Room, RoomDisplayName, RoomMemberships, RoomState, SessionChange,
    attachment::{AttachmentConfig, AttachmentInfo, BaseImageInfo},
    deserialized_responses::MemberEvent,
    encryption::VerificationState,
    media::{MediaFormat, MediaRequestParameters, MediaRetentionPolicy},
    room::power_levels::RoomPowerLevelChanges,
    ruma::{
        EventId, Int, MatrixToUri, MxcUri, OwnedEventId, OwnedRoomId, OwnedUserId, RoomId, RoomOrAliasId, UserId,
        api::{
            client::{
                device::get_device,
                receipt::create_receipt::v3::{self as create_receipt, ReceiptType},
                room::create_room::v3::{self as create_room, RoomPreset},
            },
            error::ErrorKind,
        },
        events::{
            InitialStateEvent, MessageLikeEventType, StateEventType, SyncStateEvent,
            receipt::ReceiptThread,
            relation::{RelationType, Thread as InThread},
            room::{
                MediaSource,
                encryption::RoomEncryptionEventContent,
                member::MembershipState,
                message::{
                    AddMentions, ForwardThread, Relation, ReplacementMetadata, ReplyMetadata, RoomMessageEventContent,
                    TextMessageEventContent,
                },
                power_levels::RoomPowerLevels,
            },
        },
        matrix_uri::MatrixId,
    },
    send_queue::SendHandle,
};
use matrix_sdk_base::serde_helpers::{extract_relation, extract_thread_root};
use matrix_sdk_ui::{
    room_list_service,
    sync_service::{self, SyncService},
    timeline::{
        EventSendState, EventTimelineItem, LatestEventValue, RoomExt as _, SendTarget, Timeline, TimelineDetails, TimelineFocus,
        TimelineItem, TimelineItemContent, default_event_filter,
    },
};
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{
    runtime::Handle,
    sync::{Notify, OnceCell, broadcast::error::RecvError, watch},
    task::{AbortHandle, JoinHandle},
    time::{sleep, timeout},
};

/// How long a call may take that needs only this device's own disk.
const LOCAL: Duration = Duration::from_secs(2);
/// How long `window` waits for a timeline to open before it answers from the cache.
const OPENING: Duration = Duration::from_secs(1);
/// For the calls that wait for the server. The hub gives up after a minute.
pub(crate) const REMOTE: Duration = Duration::from_secs(55);
const RETRY: Duration = Duration::from_secs(10);
/// How long the server may take to send back a change of who may do what.
const ECHO: Duration = Duration::from_secs(10);
const PAGE: u16 = 50;
/// How often the server is asked again what is in our spaces.
const SPACES_AGE: Duration = Duration::from_secs(60 * 60);
/// How many threads, and how far back, `threads` looks for by itself. Further for those with unread replies.
const THREADS: usize = 10;
const BACK: usize = 500;
const FAR_BACK: usize = 5000;
const UNREAD_THREADS: &[u8] = b"hurdling-cats.unread-threads";

pub const ENCRYPTED: &str = "End-to-end encrypted";
const NOT_ENCRYPTED: &str = "Not encrypted: the servers can read it";
pub const UNKNOWN: &str = "Not known yet whether this is encrypted";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    Connecting,
    Online,
    Offline,
    /// The server ended the session.
    Revoked,
}

pub struct Session {
    pub client: Client,
    sync: SyncService,
    pub(crate) me: OwnedUserId,
    id: String,
    name: Mutex<Option<String>>,
    pub(crate) events: Arc<dyn Events>,
    rt: Handle,
    link: Mutex<Link>,
    rows: Mutex<HashMap<OwnedRoomId, Row>>,
    chats: Mutex<HashMap<At, Arc<OnceCell<Arc<Chat>>>>>,
    /// The threads that are known in each room, by the message they hang from.
    threads: Mutex<HashMap<OwnedRoomId, HashMap<OwnedEventId, ThreadRow>>>,
    spaces: Mutex<Spaces>,
    /// Joined spaces the server has to be asked about.
    unasked: Mutex<HashSet<OwnedRoomId>>,
    ask: Notify,
    /// For as long as `requests` is remembered.
    run: String,
    /// The message each `Send` request made. Held while sending, so a repeated request waits for the first.
    requests: tokio::sync::Mutex<HashMap<(At, String), String>>,
    read: Mutex<HashMap<At, Read>>,
    /// What `marked_unread` is to become, until the server has it.
    marks: Mutex<HashMap<OwnedRoomId, bool>>,
    /// Held while telling the server what is read or marked, so that the last one set is the last told.
    telling: tokio::sync::Mutex<()>,
    /// Held while changing who may do what, which is one event that holds all of it: two at once would undo each other.
    levels: tokio::sync::Mutex<()>,
    receipts: AtomicBool,
    device_name: Mutex<Option<String>>,
    pub(crate) verification: Mutex<Option<Current>>,
    /// The rooms that sync whole.
    subscribed: tokio::sync::Mutex<HashSet<OwnedRoomId>>,
    /// `None` once stopped.
    tasks: Mutex<Option<Vec<AbortHandle>>>,
}

/// What a conversation's id names: a room, or a thread in one.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct At {
    room: OwnedRoomId,
    root: Option<OwnedEventId>,
}

impl At {
    fn parse(conversation: &str) -> Option<Self> {
        let (room, root) = match conversation.split_once("/$") {
            Some((room, _)) => (room, Some(EventId::parse(&conversation[room.len() + 1..]).ok()?)),
            None => (conversation, None),
        };
        Some(At { room: RoomId::parse(room).ok()?, root })
    }
}

impl std::fmt::Display for At {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match &self.root {
            Some(root) => write!(f, "{}/{root}", self.room),
            None => f.write_str(self.room.as_str()),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Row {
    conversation: Conversation,
    rights: Rights,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct ThreadRow {
    unread: u32,
    mentions: u32,
    read_to: Option<OwnedEventId>,
}

/// How far the person has read, until the server's own count catches up.
struct Read {
    event: OwnedEventId,
    told_server: bool,
}

struct Chat {
    at: At,
    timeline: Timeline,
    view: Mutex<View>,
    moved: watch::Sender<()>,
    loading: AtomicBool,
    /// Someone wanted older messages and they could not be fetched.
    starved: AtomicBool,
}

struct View {
    items: Vector<Arc<TimelineItem>>,
    keys: Keys,
    /// The message a thread hangs from. The SDK has it as the thread's first; the contract leaves it out.
    root: Option<OwnedEventId>,
    /// A thread that had no replies when it was opened.
    new: bool,
}

impl View {
    fn at_start(&self) -> bool {
        match &self.root {
            Some(root) => {
                self.items.iter().any(|i| i.as_event().is_some_and(|e| e.event_id() == Some(root)))
                    || self.new && self.rows().next().is_none()
            }
            None => self.items.iter().take(3).any(|i| i.is_timeline_start()),
        }
    }

    /// The messages, with their places in `items`.
    fn rows(&self) -> impl DoubleEndedIterator<Item = (usize, &EventTimelineItem)> {
        self.items
            .iter()
            .enumerate()
            .filter_map(|(i, item)| Some((i, item.as_event()?)))
            .filter(|(_, e)| self.root.is_none() || e.event_id() != self.root.as_deref())
    }

    fn position(&self, key: &str) -> Option<usize> {
        self.rows().rev().find(|(_, e)| self.keys.of(e) == key).map(|(i, _)| i)
    }

    fn position_of(&self, event: &EventId) -> Option<usize> {
        self.rows().rev().find(|(_, e)| e.event_id() == Some(event)).map(|(i, _)| i)
    }

    /// Messages from others after this one. `None` if it isn't held.
    fn after(&self, event: &EventId) -> Option<u32> {
        let mut count = 0;
        for (_, e) in self.rows().rev() {
            if e.event_id() == Some(event) {
                return Some(count);
            }
            count += u32::from(!e.is_own() && matches!(e.content(), TimelineItemContent::MsgLike(_)) && !e.content().is_redacted());
        }
        None
    }

    fn get(&self, key: &str) -> Result<Arc<TimelineItem>> {
        self.position(key).map(|i| self.items[i].clone()).ok_or_else(|| Error::new(Code::NotFound, "no such message"))
    }
}

impl Chat {
    /// Waits until the timeline shows something.
    async fn until(&self, seen: impl Fn(&View) -> bool) {
        let mut moved = self.moved.subscribe();
        while !seen(&self.view.lock().unwrap()) {
            if moved.changed().await.is_err() {
                return;
            }
        }
    }
}

/// A picture to send, as the SDK takes it.
struct Attachment {
    name: String,
    mime: String,
    info: BaseImageInfo,
    data: Vec<u8>,
}

impl Attachment {
    fn new(image: NewImage) -> Result<Self> {
        let invalid = |why: &str| Error::new(Code::Invalid, why);
        let data = BASE64_STANDARD.decode(image.data).map_err(|_| invalid("The picture is damaged."))?;
        if data.len() > MAX_IMAGE {
            return Err(invalid("The picture is too large."));
        }
        let info = BaseImageInfo {
            width: Some(image.width.into()),
            height: Some(image.height.into()),
            size: data.len().try_into().ok(),
            ..Default::default()
        };
        Ok(Self { name: image.name, mime: image.mime, info, data })
    }

    /// Has the room's queue upload it and then send it, with the text, relation and mentions of `content`.
    async fn send(self, room: &Room, content: RoomMessageEventContent) -> Result<SendHandle> {
        let mime = self.mime.parse().map_err(|_| Error::new(Code::Invalid, "That kind of picture can't be sent."))?;
        let mut relation = serde_json::to_value(&content).map_err(failed)?;
        let relation = relation.as_object_mut().and_then(|c| c.remove_entry("m.relates_to"));
        let config = AttachmentConfig {
            info: Some(AttachmentInfo::Image(self.info)),
            caption: Some(content.body()).filter(|t| !t.trim().is_empty()).map(TextMessageEventContent::plain),
            mentions: content.mentions.clone(),
            // Not as `reply`, for which the SDK may have to ask the server for that message first.
            extra_content: relation.map(|r| [r].into_iter().collect()),
            ..Default::default()
        };
        room.send_queue().send_attachment(self.name, mime, self.data, config).await.map_err(failed)
    }
}

fn address(file: &MediaSource) -> &MxcUri {
    match file {
        MediaSource::Plain(uri) => uri,
        MediaSource::Encrypted(file) => &file.url,
    }
}

fn failed(e: impl std::fmt::Display) -> Error {
    Error::new(Code::Failed, e.to_string())
}

pub(crate) fn impossible(what: &str) -> Error {
    Error::new(Code::NotPossible, what)
}

/// A change that the server refused, or that may have happened if it gave no answer.
fn refused(e: matrix_sdk::Error) -> Error {
    let code = if e.client_api_error_kind().is_some() { Code::Failed } else { Code::Unavailable };
    Error::new(code, server_error(e))
}

fn still_loading() -> Error {
    Error::new(Code::Unavailable, "Still loading.")
}

/// Whether the server gave no answer, or wants us to wait. Any other answer stays the same.
fn may_pass(e: &matrix_sdk::Error) -> bool {
    e.client_api_error_kind().is_none_or(|kind| matches!(kind, ErrorKind::LimitExceeded(_)))
}

fn no_conversation() -> Error {
    Error::new(Code::NotFound, "no such conversation")
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

impl Session {
    /// Starts syncing an account whose client is logged in. Needs no network.
    pub async fn start(client: Client, events: Arc<dyn Events>, receipts: bool) -> std::result::Result<Arc<Self>, String> {
        let me = client.user_id().ok_or("not logged in")?.to_owned();
        let sync = SyncService::builder(client.clone()).with_offline_mode().build().await.map_err(|e| e.to_string())?;
        let s = Arc::new(Self {
            sync,
            id: me.to_string(),
            me,
            name: Mutex::default(),
            events,
            rt: Handle::current(),
            link: Mutex::new(Link::Connecting),
            rows: Mutex::default(),
            chats: Mutex::default(),
            threads: Mutex::default(),
            spaces: Mutex::default(),
            unasked: Mutex::default(),
            ask: Notify::new(),
            run: new_run(),
            requests: Default::default(),
            read: Mutex::default(),
            marks: Mutex::default(),
            telling: Default::default(),
            levels: Default::default(),
            receipts: receipts.into(),
            device_name: Mutex::default(),
            verification: Mutex::default(),
            subscribed: Default::default(),
            tasks: Mutex::new(Some(vec![])),
            client,
        });
        // By default pictures would be kept without end. This keeps 400 MiB, for 60 days after they were last shown.
        let _ = s.client.media().set_media_retention_policy(MediaRetentionPolicy::new()).await;
        s.hear_verification_requests();
        // Subscribed before the first reading, so nothing falls between them.
        let (rooms, sessions) = (s.client.room_info_notable_update_receiver(), s.client.subscribe_to_session_changes());
        let (updates, cache) =
            (s.client.subscribe_to_all_room_updates(), s.client.event_cache().map(|c| c.subscribe_to_room_generic_updates()));
        s.recall_threads().await;
        s.refresh_all(0).await;
        s.refresh_spaces().await;
        s.spawn(s.clone().watch_rooms(rooms));
        s.spawn(s.clone().watch_spaces(updates.resubscribe()));
        s.spawn(s.clone().ask_about_spaces());
        if let Some(cache) = cache {
            s.spawn(s.clone().watch_threads(updates, cache));
        }
        s.spawn(s.clone().watch_session(sessions));
        s.spawn(s.clone().watch_link());
        s.spawn(s.clone().watch_send_errors());
        s.spawn(s.clone().watch_trust());
        s.sync.start().await;
        Ok(s)
    }

    /// Stops everything. The session stays valid on the server.
    pub async fn stop(&self) {
        for task in self.tasks.lock().unwrap().take().into_iter().flatten() {
            task.abort();
        }
        self.chats.lock().unwrap().clear();
        self.sync.stop().await;
    }

    /// Runs `work` until it is done or the session stops.
    pub(crate) fn spawn<T: Send + 'static>(&self, work: impl Future<Output = T> + Send + 'static) -> JoinHandle<T> {
        let mut tasks = self.tasks.lock().unwrap();
        let task = self.rt.spawn(work);
        match &mut *tasks {
            Some(tasks) => {
                tasks.retain(|t| !t.is_finished());
                tasks.push(task.abort_handle());
            }
            // A call that was still under way.
            None => task.abort(),
        }
        task
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn link(&self) -> Link {
        *self.link.lock().unwrap()
    }

    pub fn verified(&self) -> Option<bool> {
        match self.client.encryption().verification_state().get() {
            VerificationState::Unknown => None,
            VerificationState::Verified => Some(true),
            VerificationState::Unverified => Some(false),
        }
    }

    pub fn account(&self) -> Account {
        let state = match self.link() {
            Link::Revoked => AccountState::Attention("The server ended this session. Log out and log in again.".into()),
            Link::Offline => AccountState::Offline("The server can't be reached.".into()),
            Link::Connecting => AccountState::Connecting,
            Link::Online if self.verified() == Some(false) => AccountState::Attention(
                "This device isn't verified. Verify it in the Matrix app, with another device or your recovery key.".into(),
            ),
            Link::Online => AccountState::Online,
        };
        Account {
            id: self.id.clone(),
            address: self.id.clone(),
            name: self.name.lock().unwrap().clone(),
            state,
            new_groups: Invites::Addresses,
            temporary: false,
            sends_images: true,
            max_file: 0,
            run: self.run.clone(),
        }
    }

    pub fn conversations(&self) -> Vec<Conversation> {
        let outline = self.spaces.lock().unwrap().outline.clone();
        let marks = self.marks.lock().unwrap().clone();
        let rows: Vec<_> = self.rows.lock().unwrap().iter().map(|(id, row)| (id.clone(), row.conversation.clone())).collect();
        let listed: HashSet<OwnedRoomId> = rows.iter().map(|(id, _)| id.clone()).collect();
        let joined = rows
            .into_iter()
            .map(|(id, mut c)| {
                let threads: Vec<_> =
                    self.threads.lock().unwrap().get(&id).into_iter().flatten().map(|(root, t)| (root.clone(), t.clone())).collect();
                let threads: Vec<_> = threads
                    .into_iter()
                    .map(|(root, t)| self.still_unread(&At { room: id.clone(), root: Some(root) }, t.unread, t.mentions))
                    .filter(|(unread, _)| *unread > 0)
                    .collect();
                if c.kind == Kind::Group && outline.rooms.contains(&c.id) {
                    c.kind = Kind::Channel;
                }
                (c.unread, c.mentions) = self.still_unread(&At { room: id.clone(), root: None }, c.unread, c.mentions);
                c.unread_threads = threads.len() as u32;
                c.mentions = if c.kind == Kind::Direct {
                    c.unread + threads.iter().map(|t| t.0).sum::<u32>()
                } else {
                    c.mentions + threads.iter().map(|t| t.1).sum::<u32>()
                };
                c.marked_unread = marks.get(&id).copied().unwrap_or(c.marked_unread);
                c
            })
            .collect::<Vec<_>>();
        let joinable = outline.joinable.into_iter().filter(|(id, _)| !listed.contains(id)).map(|(_, j)| j.conversation);
        joined.into_iter().chain(joinable).collect()
    }

    /// The SDK's counts, less what has been read here since.
    fn still_unread(&self, at: &At, unread: u32, mentions: u32) -> (u32, u32) {
        let Some(event) = self.read.lock().unwrap().get(at).map(|r| r.event.clone()) else { return (unread, mentions) };
        let left = self.held(at).and_then(|chat| chat.view.lock().unwrap().after(&event)).unwrap_or(u32::MAX);
        (unread.min(left), mentions.min(left))
    }

    pub fn spaces(&self) -> Vec<Space> {
        let listed: HashSet<String> = self.conversations().into_iter().map(|c| c.id).collect();
        let mut spaces = self.spaces.lock().unwrap().outline.spaces.clone();
        for section in spaces.iter_mut().flat_map(|s| &mut s.sections) {
            section.conversations.retain(|id| listed.contains(id));
        }
        spaces.iter_mut().for_each(|s| s.sections.retain(|s| !s.conversations.is_empty()));
        spaces
    }

    pub fn threads(self: &Arc<Self>, conversation: &str) -> Result<Vec<Message>> {
        if self.joinable(conversation).is_some() {
            return Ok(vec![]);
        }
        let (at, room, row) = self.find(conversation)?;
        if at.root.is_some() || matches!(room.state(), RoomState::Invited) {
            return Ok(vec![]);
        }
        let chat = self.chat(&at, &room)?;
        let unread: Vec<_> = self
            .threads
            .lock()
            .unwrap()
            .get(&at.room)
            .into_iter()
            .flatten()
            .filter(|(_, t)| t.unread > 0)
            .map(|(root, _)| root.clone())
            .collect();
        let (mut found, more) = {
            let view = chat.view.lock().unwrap();
            let rows = view.rows().count();
            let found = self.messages(&at, &view, 0..view.items.len(), row.rights, true);
            let hidden = unread.iter().any(|root| view.position_of(root).is_none());
            let more = !view.at_start() && (hidden && rows < FAR_BACK || found.len() < THREADS && rows < BACK);
            (found, more)
        };
        if more {
            self.load_older(&chat);
        }
        found.sort_by_key(|m| std::cmp::Reverse(m.thread.as_ref().map(|t| t.activity_ms)));
        found.truncate(MAX_THREADS);
        Ok(found)
    }

    /// The messages in `range`, or only those with threads.
    fn messages(&self, at: &At, view: &View, range: std::ops::Range<usize>, rights: Rights, threads_only: bool) -> Vec<Message> {
        let thread = |ev: &EventTimelineItem| {
            let root = ev.event_id().filter(|_| at.root.is_none())?;
            let summary = ev.content().thread_summary();
            let at = At { room: at.room.clone(), root: Some(root.to_owned()) };
            let row = self.threads.lock().unwrap().get(&at.room).and_then(|t| t.get(root).cloned()).unwrap_or_default();
            // Replies just sent are in the thread's own timeline before they are in the summary.
            let (held, newest) = self
                .held(&at)
                .map(|chat| {
                    let view = chat.view.lock().unwrap();
                    let replies = || view.rows().filter(|(_, e)| !e.content().is_redacted());
                    (replies().count() as u32, replies().next_back().map(|(_, e)| u64::from(e.timestamp().0)))
                })
                .unwrap_or_default();
            let count = summary.as_ref().map_or(0, |s| s.num_replies).max(held);
            let latest = summary.and_then(|s| match s.latest_event {
                TimelineDetails::Ready(e) => Some(u64::from(e.timestamp.0)),
                _ => None,
            });
            (count > 0).then(|| Thread {
                conversation: at.to_string(),
                count,
                unread: self.still_unread(&at, row.unread, 0).0,
                activity_ms: latest.max(newest).unwrap_or_else(|| ev.timestamp().0.into()),
            })
        };
        translate::messages(view.items.iter(), range, &view.keys, &self.me, rights, threads_only, &thread)
    }

    pub fn members(&self, conversation: &str) -> Result<Vec<Member>> {
        if self.joinable(conversation).is_some() {
            return Ok(vec![]);
        }
        let (at, room, row) = self.find(conversation)?;
        let (members, levels) = self.local(async {
            let members = room.members_no_sync(RoomMemberships::ACTIVE).await.map_err(failed)?;
            Ok((members, room.power_levels().await.ok()))
        })?;
        // Two people who talk are not a group, though Matrix has levels for them too.
        let levels = levels.filter(|_| row.conversation.kind != Kind::Direct);
        let open = row.conversation.state == ConversationState::Joined && at.root.is_none();
        if !room.are_members_synced() && room.state() == RoomState::Joined {
            let s = self.events.clone();
            let account = self.id.clone();
            self.spawn(async move {
                if room.sync_members().await.is_ok() {
                    s.changed(&account, room.room_id().as_str());
                }
            });
        }
        Ok(members
            .iter()
            .map(|m| Member {
                address: m.user_id().to_string(),
                name: translate::real_name(m.display_name(), m.user_id()),
                me: m.user_id() == self.me,
                role: levels.as_ref().map_or(Role::Member, |l| role(l, m.user_id())),
                can: levels.as_ref().filter(|_| open).map_or(vec![], |l| member_can(l, &self.me, m.user_id())),
            })
            .collect())
    }

    pub fn window(self: &Arc<Self>, conversation: &str, before: Option<&str>, limit: u32) -> Result<Window> {
        let nothing = || match before {
            Some(_) => Err(Error::new(Code::NotFound, "no such message")),
            None => Ok(Window { messages: vec![], older: Older::Start, read_to: None }),
        };
        if self.joinable(conversation).is_some() {
            return nothing();
        }
        let (at, room, row) = self.find(conversation)?;
        if room.state() == RoomState::Invited {
            return nothing();
        }
        let chat = match self.chat_within(&at, &room, OPENING) {
            Err(e) if e.code == Code::Unavailable && before.is_none() => {
                return self.rt.block_on(async { timeout(LOCAL, self.cached(&at, &room, limit)).await }).ok().flatten().ok_or(e);
            }
            chat => chat?,
        };
        let receipt = self
            .rt
            .block_on(async { timeout(LOCAL, chat.timeline.latest_user_read_receipt_timeline_event_id(&self.me)).await })
            .ok()
            .flatten();
        let limit = limit.clamp(1, MAX_WINDOW) as usize;
        let view = chat.view.lock().unwrap();
        let end = match before {
            Some(key) => view.position(key).ok_or_else(|| Error::new(Code::NotFound, "no such message"))?,
            None => view.items.len(),
        };
        let held: Vec<usize> = view.rows().map(|(i, _)| i).filter(|i| *i < end).collect();
        let first = held.len().saturating_sub(limit);
        let at_start = view.at_start();
        // The server doesn't let everyone who has left read what came before.
        let gone = room.state() != RoomState::Joined && chat.starved.load(Ordering::SeqCst);
        if first < limit && !at_start && !gone {
            self.load_older(&chat);
        }
        if held.is_empty() && !at_start && !gone {
            return Err(Error::new(Code::Unavailable, "Older messages are still loading."));
        }
        let range = held.get(first).copied().unwrap_or(end)..end;
        let read_to = self
            .read_to(&at, &room, &view, receipt)
            .filter(|i| range.contains(i))
            .and_then(|i| view.items[i].as_event())
            .map(|e| view.keys.of(e));
        Ok(Window {
            messages: self.messages(&at, &view, range, row.rights, false),
            older: match first > 0 || !at_start {
                true if first == 0 && gone => Older::Gone,
                true => Older::More,
                false => Older::Start,
            },
            read_to,
        })
    }

    /// The newest messages of a chat whose timeline is still opening. Offline that can take minutes: the SDK asks the server
    /// about every message it can't decrypt, one after the other. Until then these can only be read.
    async fn cached(&self, at: &At, room: &Room, limit: u32) -> Option<Window> {
        let (cache, _handles) = self.client.event_cache()?.room(&at.room).await.ok()?;
        let rules = room.clone_info().room_version_rules_or_default();
        let (mut messages, mut names) = (Vec::<Message>::new(), HashMap::new());
        for event in cache.events().await.ok()? {
            let Ok(ev) = event.raw().deserialize() else { continue };
            let (sender, locked, root) = (ev.sender().to_owned(), event.kind.is_utd(), extract_thread_root(event.raw()));
            let edits = match extract_relation(event.raw()) {
                Some((RelationType::Replacement, target)) => Some(target),
                Some((RelationType::Annotation, _)) => continue,
                _ => None,
            };
            if edits.is_none() && (root != at.root || !default_event_filter(&ev, &rules)) {
                continue;
            }
            // Those that are locked would have the server asked here too.
            let body = match locked {
                true => Body::Locked,
                false => match TimelineItemContent::from_event(room, event).await {
                    Some(content) => translate::body(&content).0,
                    None => continue,
                },
            };
            if let Some(target) = edits {
                let of = |m: &&mut Message| {
                    m.key == target.as_str() && m.sender.address == sender.as_str() && matches!(m.body, Body::Text { .. })
                };
                if let Some(m) = messages.iter_mut().find(of).filter(|_| !locked) {
                    (m.body, m.edited) = (body, true);
                }
                continue;
            }
            if !names.contains_key(&sender) {
                let member = room.get_member_no_sync(&sender).await.ok().flatten();
                names.insert(sender.clone(), member.and_then(|m| translate::real_name(m.display_name(), &sender)));
            }
            let me = sender == self.me;
            messages.push(Message {
                key: ev.event_id().to_string(),
                sender: Sender { address: sender.to_string(), name: names[&sender].clone(), me },
                timestamp_ms: ev.origin_server_ts().0.into(),
                body,
                reply_to: None,
                edited: false,
                reactions: vec![],
                sent: me.then_some(Sent::Accepted),
                thread: None,
                can: vec![],
                disappears: None,
            });
        }
        if messages.is_empty() {
            return None;
        }
        messages.drain(..messages.len().saturating_sub(limit.clamp(1, MAX_WINDOW) as usize));
        Some(Window { messages, older: Older::More, read_to: None })
    }

    pub fn image(self: &Arc<Self>, conversation: &str, key: &str) -> Result<String> {
        let nothing = || Error::new(Code::NotFound, "no such message");
        if self.joinable(conversation).is_some() {
            return Err(nothing());
        }
        let (at, room, _) = self.find(conversation)?;
        if room.state() == RoomState::Invited {
            return Err(nothing());
        }
        let chat = self.chat_within(&at, &room, REMOTE)?;
        let find = |view: &View| {
            let item = view.get(key)?;
            let ev = item.as_event().expect("found by its key");
            let (file, _) = translate::picture(ev.content()).ok_or_else(|| impossible("This message has no picture."))?;
            Ok((file, ev.event_id().is_none()))
        };
        self.remote(async {
            loop {
                let (source, sending) = find(&chat.view.lock().unwrap())?;
                let moved = |v: &View| !matches!(find(v), Ok((file, _)) if address(&file) == address(&source));
                let file = MediaRequestParameters { source: source.clone(), format: MediaFormat::File };
                match self.client.media().get_media_content(&file, true).await {
                    Ok(data) if data.len() > MAX_IMAGE => return Err(impossible("This picture is too large.")),
                    Ok(data) => return Ok(BASE64_STANDARD.encode(data)),
                    // Once uploaded, the file has another address. The message says so a moment after the store.
                    Err(_) if sending && timeout(LOCAL, chat.until(moved)).await.is_ok() => {}
                    Err(e @ matrix_sdk::Error::Http(_)) => {
                        let code = if e.client_api_error_kind().is_some() { Code::Failed } else { Code::Unavailable };
                        return Err(Error::new(code, server_error(e)));
                    }
                    Err(e) => return Err(failed(e)),
                }
            }
        })
    }

    /// Where the newest message that was read is: the latest place anyone knows of.
    fn read_to(&self, at: &At, room: &Room, view: &View, receipt: Option<OwnedEventId>) -> Option<usize> {
        let here = self.read.lock().unwrap().get(at).map(|r| r.event.clone());
        let counted = match &at.root {
            Some(root) => self.threads.lock().unwrap().get(&at.room).and_then(|t| t.get(root)?.read_to.clone()),
            None => room.read_receipts().latest_active.map(|r| r.event_id),
        };
        let read = [here, receipt, counted].into_iter().flatten().filter_map(|e| view.position_of(&e)).max()?;
        // What we said right after it needs no reading.
        Some(view.rows().skip_while(|(i, _)| *i <= read).take_while(|(_, e)| e.is_own()).last().map_or(read, |(i, _)| i))
    }

    pub fn act(self: &Arc<Self>, conversation: &str, action: Action) -> Result<Option<String>> {
        action.meant_for(&self.run)?;
        let closed = |action| {
            Err(match action {
                Action::Send { .. } | Action::SendFile { .. } => impossible("You aren't in this conversation."),
                Action::MarkUnread { .. } => impossible("Only conversations you are in can be marked."),
                _ => Error::new(Code::NotFound, "no such message"),
            })
        };
        if self.joinable(conversation).is_some() {
            return closed(action);
        }
        let (at, room, row) = self.find(conversation)?;
        if room.state() == RoomState::Invited {
            return closed(action);
        }
        if let Action::MarkUnread { on } = action {
            if at.root.is_some() || room.state() != RoomState::Joined {
                return Err(impossible("Matrix can only mark whole rooms you are in."));
            }
            self.mark(&room, on);
            return Ok(None);
        }
        let chat = self.chat(&at, &room)?;
        let find = |key: &str| chat.view.lock().unwrap().get(key);
        let allowed = |item: &TimelineItem, can: Can| {
            let ev = item.as_event().expect("found by its key");
            if translate::can(ev, row.rights).contains(&can) {
                Ok(ev.clone())
            } else {
                Err(impossible("This can't be done to that message."))
            }
        };
        match action {
            Action::SendFile { .. } => return Err(impossible("Files can't be sent here yet.")),
            Action::Send { text, reply_to, request, image, .. } => {
                if text.trim().is_empty() && image.is_none() {
                    return Err(Error::new(Code::Invalid, "The message is empty."));
                }
                let reply_to = reply_to.map(|key| find(&key)).transpose()?;
                let image = image.map(Attachment::new).transpose()?;
                let compose = || {
                    if !row.rights.write {
                        return Err(impossible("You can't write here."));
                    }
                    let mut content = RoomMessageEventContent::text_plain(text);
                    if let Some(item) = &reply_to {
                        let ev = allowed(item, Can::Reply)?;
                        let id = ev.event_id().expect("only sent messages offer a reply");
                        content = content.make_reply_to(ReplyMetadata::new(id, ev.sender(), None), ForwardThread::No, AddMentions::Yes);
                        if let Some(root) = at.root.clone().or_else(|| ev.content().thread_root()) {
                            content.relates_to = Some(Relation::Thread(InThread::reply(root, id.to_owned())));
                        }
                    } else if let Some(root) = &at.root {
                        // Clients without threads show this as a reply to the newest one.
                        let newest =
                            chat.view.lock().unwrap().rows().filter_map(|(_, e)| e.event_id()).next_back().unwrap_or(root).to_owned();
                        content.relates_to = Some(Relation::Thread(InThread::plain(root.clone(), newest)));
                    }
                    Ok(content)
                };
                let content = compose();
                let (s, asked) = (self.clone(), (at.clone(), request));
                // On its own, so that the request is noted even if this call can't wait for it.
                let sending = self.spawn(async move {
                    let mut requests = s.requests.lock().await;
                    if let Some(key) = requests.get(&asked) {
                        return Ok(Some(key.clone()));
                    }
                    let content = content?;
                    let sent = match image {
                        Some(image) => image.send(&room, content).await?,
                        None => chat.timeline.send(content.into()).await.map_err(failed)?,
                    };
                    let key = sent.transaction_id().to_string();
                    requests.insert(asked, key.clone());
                    drop(requests);
                    let _ = timeout(LOCAL, chat.until(|v| v.position(&key).is_some())).await;
                    Ok(Some(key))
                });
                return self.local(async { sending.await.map_err(failed)? });
            }
            Action::Retry { key } => {
                let item = find(&key)?;
                let ev = item.as_event().expect("found by its key");
                if !matches!(ev.send_state(), Some(EventSendState::SendingFailed { is_recoverable: false, .. })) {
                    return Err(impossible("This message didn't fail."));
                }
                let id = ev.identifier();
                self.run(
                    &chat,
                    move |c| async move { c.timeline.retry_send(&id, SendTarget::Event).await.map(drop) },
                    |v| {
                        v.get(&key).is_ok_and(|i| {
                            !matches!(
                                i.as_event().and_then(|e| e.send_state()),
                                Some(EventSendState::SendingFailed { is_recoverable: false, .. })
                            )
                        })
                    },
                )?;
            }
            Action::Edit { key, text } => {
                let ev = allowed(&*find(&key)?, Can::Edit)?;
                if text.trim().is_empty() {
                    return Err(Error::new(Code::Invalid, "The message is empty."));
                }
                let content = RoomMessageEventContent::text_plain(&text);
                let id = ev.identifier();
                self.run(
                    &chat,
                    move |c| async move {
                        match ev.event_id() {
                            // Timeline::edit may ask the server for the original first.
                            Some(event) => c
                                .timeline
                                .send(content.make_replacement(ReplacementMetadata::new(event.to_owned(), None)).into())
                                .await
                                .map(drop),
                            None => c.timeline.edit(&id, matrix_sdk::room::edit::EditedContent::RoomMessage(content.into())).await,
                        }
                    },
                    |v| v.get(&key).is_ok_and(|i| i.as_event().and_then(|e| e.content().as_message()).is_some_and(|m| m.body() == text)),
                )?;
            }
            Action::Delete { key } => {
                let id = allowed(&*find(&key)?, Can::Delete)?.identifier();
                self.run(
                    &chat,
                    move |c| async move { c.timeline.redact(&id, None).await },
                    |v| v.get(&key).is_err() || v.get(&key).is_ok_and(|i| i.as_event().is_some_and(|e| e.content().is_redacted())),
                )?;
            }
            Action::React { key, emoji, on } => {
                let ev = allowed(&*find(&key)?, Can::React)?;
                if emoji.is_empty() {
                    return Err(Error::new(Code::Invalid, "No emoji was given."));
                }
                let mine =
                    |ev: &EventTimelineItem, me: &UserId, emoji: &str| ev.reactions().get(emoji).is_some_and(|who| who.contains_key(me));
                if mine(&ev, &self.me, &emoji) != on {
                    let (id, me, wanted) = (ev.identifier(), self.me.clone(), emoji.clone());
                    self.run(
                        &chat,
                        move |c| async move {
                            // Taking away one that is just being sent does nothing: it has to be tried again after.
                            for _ in 0..20 {
                                let now = c
                                    .timeline
                                    .items()
                                    .await
                                    .iter()
                                    .filter_map(|i| i.as_event())
                                    .find(|e| e.identifier() == id)
                                    .map(|e| mine(e, &me, &wanted));
                                if now.is_none_or(|now| now == on) {
                                    break;
                                }
                                c.timeline.toggle_reaction(&id, &wanted).await?;
                                sleep(Duration::from_millis(250)).await;
                            }
                            Ok(())
                        },
                        |v| v.get(&key).is_ok_and(|i| i.as_event().is_some_and(|e| mine(e, &self.me, &emoji) == on)),
                    )?;
                }
            }
            Action::MarkRead { key } => self.mark_read(&at, &room, &chat, &key)?,
            Action::MarkUnread { .. } => unreachable!("answered above"),
            Action::Thread { key } => {
                let ev = allowed(&*find(&key)?, Can::Thread)?;
                let root = ev.event_id().expect("only sent messages offer a thread");
                return Ok(Some(At { room: at.room, root: Some(root.to_owned()) }.to_string()));
            }
        }
        Ok(None)
    }

    pub fn open_chat(&self, address: &str) -> Result<String> {
        let address = address.trim();
        let invalid = || Error::new(Code::Invalid, "That isn't a Matrix address: it looks like @user:server or #room:server.");
        let (target, mut via) = match MatrixToUri::parse(address) {
            Ok(uri) => (
                match uri.id() {
                    MatrixId::User(u) => u.to_string(),
                    MatrixId::Room(r) => r.to_string(),
                    MatrixId::RoomAlias(r) => r.to_string(),
                    _ => return Err(invalid()),
                },
                uri.via().to_vec(),
            ),
            Err(_) => (address.to_owned(), vec![]),
        };
        self.remote(async {
            let room = if target.starts_with('@') {
                let user = UserId::parse(&target).map_err(|_| invalid())?;
                if user == self.me {
                    return Err(Error::new(Code::Invalid, "That is your own address."));
                }
                let invite = stream::iter(self.client.invited_rooms())
                    .filter(|r| {
                        let (r, user) = (r.clone(), user.clone());
                        Box::pin(async move { invited_by(&r, &user).await })
                    })
                    .next()
                    .await;
                let mut existing = None;
                for room in self.client.get_dm_rooms(&user) {
                    // They may have left it.
                    let member = room.get_member(&user).await.map_err(failed)?;
                    if member.is_some_and(|m| matches!(m.membership(), MembershipState::Join | MembershipState::Invite)) {
                        existing = Some(room);
                        break;
                    }
                }
                match (existing, invite) {
                    (Some(room), _) => room,
                    (None, Some(room)) => {
                        room.join().await.map_err(failed)?;
                        room
                    }
                    (None, None) => self.client.create_dm(&user).await.map_err(failed)?,
                }
            } else {
                let room = RoomOrAliasId::parse(&target).map_err(|_| invalid())?;
                via.extend(room.server_name().map(ToOwned::to_owned));
                self.client.join_room_by_id_or_alias(&room, &via).await.map_err(failed)?
            };
            Ok(room.room_id().to_string())
        })
        .inspect(|id| self.refresh_now(id))
    }

    /// Makes an encrypted room that people come into by invitation only.
    pub fn create_group(&self, name: &str) -> Result<String> {
        let name = name.trim();
        if name.is_empty() {
            return Err(Error::new(Code::Invalid, "The group needs a name."));
        }
        let mut request = create_room::Request::new();
        request.name = Some(name.into());
        request.preset = Some(RoomPreset::PrivateChat);
        request.initial_state =
            vec![InitialStateEvent::with_empty_state_key(RoomEncryptionEventContent::with_recommended_defaults()).to_raw_any()];
        self.remote(async { self.client.create_room(request).await.map(|room| room.room_id().to_string()).map_err(refused) })
            .inspect(|id| self.refresh_now(id))
    }

    pub fn invite(&self, conversation: &str, addresses: &[String]) -> Result<()> {
        let nobody = || impossible("You can't invite people here.");
        if self.joinable(conversation).is_some() {
            return Err(nobody());
        }
        let (at, room, row) = self.find(conversation)?;
        if at.root.is_some() || row.conversation.invites != Invites::Addresses {
            return Err(nobody());
        }
        let invalid = |a: &str, why: &str| Error::new(Code::Invalid, format!("{a} can't be invited: {why}"));
        let mut people = Vec::new();
        for address in addresses {
            let user = UserId::parse(address.trim()).map_err(|_| invalid(address, "a Matrix address looks like @user:server."))?;
            if user == self.me {
                return Err(invalid(address, "that is your own address."));
            }
            people.push(user);
        }
        self.remote(async {
            let mut refused = Vec::new();
            for user in people {
                let member = room.get_member_no_sync(&user).await.map_err(failed)?;
                if member.is_some_and(|m| matches!(m.membership(), MembershipState::Join | MembershipState::Invite)) {
                    continue;
                }
                if let Err(e) = room.invite_user_by_id(&user).await {
                    refused.push(format!("{user}: {}", server_error(e)));
                }
            }
            if refused.is_empty() { Ok(()) } else { Err(failed(format!("Not invited: {}", refused.join("; ")))) }
        })
    }

    pub fn invite_link(&self, conversation: &str) -> Result<InviteLink> {
        if self.joinable(conversation).is_none() {
            self.find(conversation)?;
        }
        Err(impossible("Matrix has no invitation links. Invite people by address."))
    }

    pub fn accept_invite(&self, conversation: &str) -> Result<()> {
        if let Some(open) = self.joinable(conversation) {
            let id = RoomId::parse(conversation).map_err(|_| no_conversation())?;
            self.remote(async { self.client.join_room_by_id_or_alias((&*id).into(), &open.via).await.map_err(failed) })?;
        } else {
            let (at, room, _) = self.find(conversation)?;
            if at.root.is_some() || room.state() != RoomState::Invited {
                return Err(impossible("There is no invite here."));
            }
            self.remote(async { room.join().await.map_err(failed) })?;
        }
        self.refresh_now(conversation);
        Ok(())
    }

    pub fn leave(&self, conversation: &str) -> Result<()> {
        if self.joinable(conversation).is_some() {
            return Err(impossible("You haven't joined this."));
        }
        let (at, room, _) = self.find(conversation)?;
        if at.root.is_some() {
            return Err(impossible("A thread can't be left on its own."));
        }
        self.remote(async {
            match room.state() {
                RoomState::Left | RoomState::Banned => room.forget().await.map_err(failed),
                _ => room.leave().await.map_err(failed),
            }
        })?;
        self.forget(&at.room);
        self.refresh_now(conversation);
        Ok(())
    }

    pub fn manage(&self, conversation: &str, change: Change) -> Result<()> {
        let not_allowed = || impossible("You aren't allowed to change this.");
        if self.joinable(conversation).is_some() {
            return Err(not_allowed());
        }
        let (at, room, Row { conversation: c, .. }) = self.find(conversation)?;
        let offered = |what: GroupCan| if at.root.is_none() && c.can.contains(&what) { Ok(()) } else { Err(not_allowed()) };
        let member = |address: &str| {
            let found = self.members(conversation)?.into_iter().find(|m| m.address == address);
            let member = found.ok_or_else(|| Error::new(Code::NotFound, "They aren't in this group."))?;
            let user = UserId::parse(address).map_err(failed)?;
            Ok::<_, Error>((member, user))
        };
        match change {
            Change::Rename { name } => {
                offered(GroupCan::Rename)?;
                let name = name.trim().to_owned();
                if name.is_empty() {
                    return Err(Error::new(Code::Invalid, "The group needs a name."));
                }
                self.remote(async { room.set_name(name).await.map(drop).map_err(refused) })
            }
            Change::SetInviters { who } => {
                offered(GroupCan::SetInviters)?;
                let change = async |levels: RoomPowerLevels| {
                    let level = if who == Inviters::Admins { admin_level(&levels).unwrap_or(levels.invite) } else { levels.users_default };
                    room.apply_power_level_changes(RoomPowerLevelChanges { invite: Some(level.into()), ..Default::default() }).await
                };
                self.set_levels(&room, |l| inviters(l) == Some(who), change)
            }
            Change::SetRole { address, role: new } => {
                let (member, user) = member(&address)?;
                if !member.can.contains(&MemberCan::SetRole) {
                    return Err(not_allowed());
                }
                let change = async |levels: RoomPowerLevels| {
                    let level = admin_level(&levels).filter(|_| new == Role::Admin).unwrap_or(levels.users_default);
                    room.update_power_levels(vec![(&user, level)]).await.map(drop)
                };
                self.set_levels(&room, |l| role(l, &user) == new, change)
            }
            Change::Remove { address } => {
                let (member, user) = member(&address)?;
                if !member.can.contains(&MemberCan::Remove) {
                    return Err(not_allowed());
                }
                self.remote(async { room.kick_user(&user, None).await.map_err(refused) })
            }
            Change::SetDisappearing { .. } => Err(impossible("Messages can't be made to disappear here.")),
        }
    }

    /// Changes who may do what, unless it is so already, and waits until that is known here, for the next change to build on.
    fn set_levels(
        &self,
        room: &Room,
        done: impl Fn(&RoomPowerLevels) -> bool,
        change: impl AsyncFnOnce(RoomPowerLevels) -> matrix_sdk::Result<()>,
    ) -> Result<()> {
        self.remote(async {
            let _one = self.levels.lock().await;
            let levels = room.power_levels().await.map_err(failed)?;
            if done(&levels) {
                return Ok(());
            }
            change(levels).await.map_err(refused)?;
            let known = async {
                while !room.power_levels().await.is_ok_and(|l| done(&l)) {
                    sleep(Duration::from_millis(50)).await;
                }
            };
            let _ = timeout(ECHO, known).await;
            Ok(())
        })
    }

    /// Drops what is held here of a room that was left.
    fn forget(&self, room: &RoomId) {
        self.chats.lock().unwrap().retain(|at, _| at.room != room);
        self.read.lock().unwrap().retain(|at, _| at.room != room);
        self.threads.lock().unwrap().remove(room);
        self.marks.lock().unwrap().remove(room);
    }

    fn find(&self, conversation: &str) -> Result<(At, Room, Row)> {
        let at = At::parse(conversation).ok_or_else(no_conversation)?;
        let mut row = self.rows.lock().unwrap().get(&at.room).cloned().ok_or_else(no_conversation)?;
        let room = self.client.get_room(&at.room).ok_or_else(no_conversation)?;
        row.rights.threads = at.root.is_none();
        if at.root.is_some() && room.state() == RoomState::Invited {
            return Err(no_conversation());
        }
        Ok((at, room, row))
    }

    /// The room, if it is one that we could join from a space.
    fn joinable(&self, conversation: &str) -> Option<Joinable> {
        let id = RoomId::parse(conversation).ok()?;
        if self.rows.lock().unwrap().contains_key(&id) {
            return None;
        }
        self.spaces.lock().unwrap().outline.joinable.get(&id).cloned()
    }

    fn held(&self, at: &At) -> Option<Arc<Chat>> {
        self.chats.lock().unwrap().get(at)?.get().cloned()
    }

    fn changed(&self, at: &At) {
        self.events.changed(&self.id, &at.to_string());
        if at.root.is_some() {
            self.events.changed(&self.id, at.room.as_str());
        }
    }

    /// The timeline of a room or thread, kept from its first use on.
    fn chat(self: &Arc<Self>, at: &At, room: &Room) -> Result<Arc<Chat>> {
        self.chat_within(at, room, LOCAL)
    }

    fn chat_within(self: &Arc<Self>, at: &At, room: &Room, wait: Duration) -> Result<Arc<Chat>> {
        let cell = self.chats.lock().unwrap().entry(at.clone()).or_default().clone();
        if let Some(chat) = cell.get() {
            return Ok(chat.clone());
        }
        let (s, at, room) = (self.clone(), at.clone(), room.clone());
        // On its own, so that it finishes even if this call can't wait for it.
        let opening = self.spawn(async move {
            let mut first = false;
            let chat = cell
                .get_or_try_init(|| {
                    first = true;
                    s.open(&at, &room)
                })
                .await
                .cloned();
            // Not after a failure, or whoever reads again when told would do so forever.
            if first && chat.is_ok() {
                s.events.changed(&s.id, &at.to_string());
            }
            chat
        });
        self.rt.block_on(async { timeout(wait, opening).await }).unwrap_or_else(|_| Ok(Err(still_loading()))).map_err(failed)?
    }

    async fn open(self: &Arc<Self>, at: &At, room: &Room) -> Result<Arc<Chat>> {
        let focus = match &at.root {
            Some(root) => TimelineFocus::Thread { thread_id: root.clone() },
            None => TimelineFocus::Live { hide_threaded_events: true },
        };
        let s = self.clone();
        self.spawn(async move { s.subscribe_open().await });
        // Before the thread is opened, which makes the SDK think it knows it.
        let new = at.root.as_ref().is_some_and(|root| {
            self.held(&At { room: at.room.clone(), root: None }).is_some_and(|parent| {
                let view = parent.view.lock().unwrap();
                view.position_of(root)
                    .and_then(|i| view.items[i].as_event())
                    .is_some_and(|e| e.content().thread_summary().is_none_or(|s| s.num_replies == 0))
            })
        });
        let timeline = room.timeline_builder().with_focus(focus).build().await.map_err(failed)?;
        let (items, mut changes) = timeline.subscribe().await;
        let mut keys = Keys::default();
        items.iter().for_each(|i| keys.learn(i));
        let chat = Arc::new(Chat {
            at: at.clone(),
            timeline,
            view: Mutex::new(View { items, keys, root: at.root.clone(), new }),
            moved: watch::Sender::new(()),
            loading: false.into(),
            starved: false.into(),
        });
        self.complete_quotes(&chat);
        self.take_back_refused(&chat);
        // Without holding the chat, which would keep one that was left.
        let (s, watched) = (self.clone(), Arc::downgrade(&chat));
        self.spawn(async move {
            while let Some(diffs) = changes.next().await {
                let Some(watched) = watched.upgrade() else { return };
                let mut deleted = Vec::new();
                {
                    let mut view = watched.view.lock().unwrap();
                    for diff in diffs {
                        use eyeball_im::VectorDiff::*;
                        if let Set { index, value } = &diff
                            && value.as_event().is_some_and(|e| e.content().is_redacted())
                            && let Some((file, _)) =
                                view.items.get(*index).and_then(|i| i.as_event()).and_then(|e| translate::picture(e.content()))
                        {
                            deleted.push(file);
                        }
                        match &diff {
                            Append { values } | Reset { values } => values.iter().for_each(|i| view.keys.learn(i)),
                            PushFront { value } | PushBack { value } | Insert { value, .. } | Set { value, .. } => view.keys.learn(value),
                            _ => {}
                        }
                        diff.apply(&mut view.items);
                    }
                }
                for file in deleted {
                    let _ = s.client.media().remove_media_content_for_uri(address(&file)).await;
                }
                watched.moved.send_replace(());
                s.complete_quotes(&watched);
                s.take_back_refused(&watched);
                s.changed(&watched.at);
            }
        });
        if at.root.is_some() {
            // Its room is open already, or is about to be.
            return Ok(chat);
        }
        let (watched, room) = (chat.clone(), room.clone());
        self.spawn(async move {
            if !room.are_members_synced() {
                watched.timeline.fetch_members().await;
            }
        });
        Ok(chat)
    }

    /// Has the rooms with an open chat or thread synced whole, not just their newest message. One at a time, or an older set
    /// could replace a newer one.
    async fn subscribe_open(&self) {
        let mut subscribed = self.subscribed.lock().await;
        let open: HashSet<_> = self.chats.lock().unwrap().keys().map(|at| at.room.clone()).collect();
        if *subscribed != open {
            self.sync.room_list_service().set_room_subscriptions(&open.iter().map(|id| &**id).collect::<Vec<_>>()).await;
            *subscribed = open;
        }
    }

    /// Fetches the messages that replies quote and that aren't held.
    fn complete_quotes(self: &Arc<Self>, chat: &Arc<Chat>) {
        let missing: Vec<OwnedEventId> = chat
            .view
            .lock()
            .unwrap()
            .items
            .iter()
            .filter_map(|i| i.as_event())
            .filter(|e| e.content().in_reply_to().is_some_and(|r| matches!(r.event, TimelineDetails::Unavailable)))
            .filter_map(|e| e.event_id().map(ToOwned::to_owned))
            .collect();
        if !missing.is_empty() && self.link() == Link::Online {
            let chat = chat.clone();
            self.spawn(async move {
                for id in missing {
                    let _ = chat.timeline.fetch_details_for_event(&id).await;
                }
            });
        }
    }

    /// A refused edit, deletion or reaction holds up everything sent after it, and the contract can't show that it
    /// failed. So it is taken back, and the message looks as before. A refused message stays, to be retried or deleted.
    fn take_back_refused(self: &Arc<Self>, chat: &Arc<Chat>) {
        let refused = |state: Option<&EventSendState>| matches!(state, Some(EventSendState::SendingFailed { is_recoverable: false, .. }));
        let mut back = Vec::new();
        for ev in chat.view.lock().unwrap().items.iter().filter_map(|i| i.as_event()) {
            if refused(ev.edit_send_state()) {
                back.push((ev.identifier(), SendTarget::Edit));
            }
            if refused(ev.redaction_send_state()) {
                back.push((ev.identifier(), SendTarget::Redaction));
            }
            for (key, who) in ev.reactions().iter() {
                if who.get(&self.me).is_some_and(|r| refused(r.send_state.as_ref())) {
                    back.push((ev.identifier(), SendTarget::Reaction { key: key.clone() }));
                }
            }
        }
        if !back.is_empty() {
            let chat = chat.clone();
            self.spawn(async move {
                for (id, target) in back {
                    let _ = chat.timeline.abort_send(&id, target).await;
                }
            });
        }
    }

    fn load_older(self: &Arc<Self>, chat: &Arc<Chat>) {
        if chat.loading.swap(true, Ordering::SeqCst) {
            return;
        }
        let (s, chat) = (self.clone(), chat.clone());
        self.spawn(async move {
            let count = async || chat.timeline.items().await.iter().filter(|i| i.as_event().is_some()).count();
            let before = count().await;
            // A page may hold nothing that is shown.
            let arrived = loop {
                match timeout(REMOTE, chat.timeline.paginate_backwards(PAGE)).await {
                    Ok(Ok(at_start)) if at_start || count().await > before => break true,
                    Ok(Ok(_)) => {}
                    _ => break false,
                }
            };
            chat.starved.store(!arrived, Ordering::SeqCst);
            chat.loading.store(false, Ordering::SeqCst);
            // Those who have left are told that there is nothing more.
            if arrived || s.client.get_room(&chat.at.room).is_none_or(|r| r.state() != RoomState::Joined) {
                s.events.changed(&s.id, &chat.at.to_string());
            }
        });
    }

    fn mark_read(self: &Arc<Self>, at: &At, room: &Room, chat: &Chat, key: &str) -> Result<()> {
        let (event, old) = {
            let view = chat.view.lock().unwrap();
            let last = view.position(key).ok_or_else(|| Error::new(Code::NotFound, "no such message"))?;
            // The message itself may still be on its way out.
            (
                view.rows().rev().skip_while(|(i, _)| *i > last).find_map(|(_, e)| e.event_id()).map(ToOwned::to_owned),
                self.read_to(at, room, &view, None).is_some_and(|read| read > last),
            )
        };
        // What was read stays read.
        if let Some(event) = event.filter(|_| !old) {
            self.read.lock().unwrap().insert(at.clone(), Read { event, told_server: false });
        }
        if at.root.is_none()
            && room.state() == RoomState::Joined
            && self.marks.lock().unwrap().get(&at.room).copied().unwrap_or(room.is_marked_unread())
        {
            self.mark(room, false);
        }
        self.events.conversations_changed(&self.id);
        if at.root.is_some() {
            self.events.changed(&self.id, at.room.as_str());
        }
        self.keep_telling_read(at, room);
        Ok(())
    }

    fn keep_telling_read(self: &Arc<Self>, at: &At, room: &Room) {
        let (s, at, room) = (self.clone(), at.clone(), room.clone());
        self.spawn(async move { while s.tell_read(&at, &room).await && s.still_online().await {} });
    }

    /// Waits before the server is told again. If the connection is lost, `back_online` does it.
    async fn still_online(&self) -> bool {
        sleep(RETRY).await;
        self.link() == Link::Online
    }

    /// Answers whether it has to be tried again: a request can fail while the connection as a whole is fine.
    async fn tell_read(&self, at: &At, room: &Room) -> bool {
        let _one = self.telling.lock().await;
        let Some(event) = self.read.lock().unwrap().get(at).filter(|r| !r.told_server).map(|r| r.event.clone()) else { return false };
        // Others never see a private one, but our own devices do.
        let receipt = if self.receipts.load(Ordering::SeqCst) { ReceiptType::Read } else { ReceiptType::ReadPrivate };
        let thread = at.root.clone().map_or(ReceiptThread::Main, ReceiptThread::Thread);
        let mut told = room.send_single_receipt(receipt, thread, event.clone()).await;
        if told.is_ok() && at.root.is_none() {
            // `send_single_receipt` would also take away a mark that was set since.
            let request = create_receipt::Request::new(at.room.clone(), ReceiptType::FullyRead, event.clone());
            told = self.client.send(request).await.map(drop).map_err(Into::into);
        }
        if let Err(e) = told {
            return may_pass(&e);
        }
        if let Some(read) = self.read.lock().unwrap().get_mut(at).filter(|r| r.event == event) {
            read.told_server = true;
        }
        false
    }

    fn mark(self: &Arc<Self>, room: &Room, on: bool) {
        self.marks.lock().unwrap().insert(room.room_id().to_owned(), on);
        self.events.conversations_changed(&self.id);
        self.keep_telling_mark(room);
    }

    fn keep_telling_mark(self: &Arc<Self>, room: &Room) {
        let (s, room) = (self.clone(), room.clone());
        self.spawn(async move { while s.tell_mark(&room).await && s.still_online().await {} });
    }

    /// Answers whether it has to be tried again.
    async fn tell_mark(&self, room: &Room) -> bool {
        let _one = self.telling.lock().await;
        let Some(on) = self.marks.lock().unwrap().get(room.room_id()).copied() else { return false };
        if let Err(e) = room.set_unread_flag(on).await {
            return may_pass(&e);
        }
        // From here on another client's change counts again. Sync brings our own within moments.
        let _ = timeout(LOCAL, async {
            while room.is_marked_unread() != on {
                sleep(Duration::from_millis(50)).await;
            }
        })
        .await;
        self.refresh(room.room_id(), now_ms()).await;
        let mut marks = self.marks.lock().unwrap();
        if marks.get(room.room_id()) == Some(&on) {
            marks.remove(room.room_id());
        }
        false
    }

    pub fn receipts(&self) -> bool {
        self.receipts.load(Ordering::SeqCst)
    }

    pub fn set_receipts(&self, on: bool) {
        self.receipts.store(on, Ordering::SeqCst);
    }

    pub fn device_name(&self) -> Option<String> {
        self.device_name.lock().unwrap().clone()
    }

    /// Tries to reach the server now rather than later.
    pub fn reconnect(self: &Arc<Self>) {
        let s = self.clone();
        self.spawn(async move { s.sync.start().await });
    }

    /// Starts `work` and waits until the timeline shows its effect. Work that can't finish yet goes on by itself.
    fn run<W>(&self, chat: &Arc<Chat>, work: impl FnOnce(Arc<Chat>) -> W, seen: impl Fn(&View) -> bool) -> Result<()>
    where
        W: Future<Output = std::result::Result<(), matrix_sdk_ui::timeline::Error>> + Send + 'static,
    {
        let mut work = self.rt.spawn(work(chat.clone()));
        self.rt.block_on(async {
            let shown = async {
                tokio::select! {
                    biased;
                    () = chat.until(&seen) => Ok(()),
                    done = &mut work => {
                        done.map_err(failed)?.map_err(failed)?;
                        chat.until(&seen).await;
                        Ok(())
                    }
                }
            };
            timeout(LOCAL, shown).await.unwrap_or(Ok(()))
        })
    }

    fn local<T>(&self, work: impl Future<Output = Result<T>>) -> Result<T> {
        self.rt.block_on(async { timeout(LOCAL, work).await }).unwrap_or_else(|_| Err(still_loading()))
    }

    fn remote<T>(&self, work: impl Future<Output = Result<T>>) -> Result<T> {
        self.rt
            .block_on(async { timeout(REMOTE, work).await })
            .unwrap_or_else(|_| Err(Error::new(Code::Unavailable, "The server didn't answer in time.")))
    }

    fn refresh_now(&self, conversation: &str) {
        if let Ok(id) = RoomId::parse(conversation) {
            self.rt.block_on(self.refresh(&id, now_ms()));
            self.events.conversations_changed(&self.id);
        }
    }

    async fn refresh_all(self: &Arc<Self>, first_seen: u64) {
        let rooms = self.client.rooms();
        stream::iter(&rooms)
            .for_each_concurrent(16, |r| async {
                self.refresh(r.room_id(), first_seen).await;
            })
            .await;
        let s = self.clone();
        self.spawn(async move {
            for room in rooms {
                s.follow(room.room_id()).await;
            }
        });
    }

    /// Has the SDK keep the room's newest message, for the preview.
    async fn follow(&self, id: &RoomId) {
        if let Some(latest) = self.client.latest_events().await {
            let _ = latest.listen_to_room(id).await;
        }
    }

    /// Reads the joined spaces again, and has the server asked about those that changed.
    async fn refresh_spaces(&self) {
        let joined = spaces::read(&self.client).await;
        let (changed, news) = {
            let mut spaces = self.spaces.lock().unwrap();
            let before = spaces.outline.clone();
            (spaces.set_joined(&self.client, joined), spaces.outline != before)
        };
        if !changed.is_empty() {
            self.unasked.lock().unwrap().extend(changed);
            self.ask.notify_one();
        }
        if news {
            self.events.conversations_changed(&self.id);
        }
    }

    async fn watch_spaces(self: Arc<Self>, mut updates: tokio::sync::broadcast::Receiver<matrix_sdk::sync::RoomUpdates>) {
        loop {
            let spaces = match updates.recv().await {
                Ok(update) => {
                    let known = self.spaces.lock().unwrap().joined();
                    update.iter_all_room_ids().any(|id| known.contains(id) || self.client.get_room(id).is_some_and(|r| r.is_space()))
                }
                Err(RecvError::Lagged(_)) => true,
                Err(RecvError::Closed) => return,
            };
            if spaces {
                self.refresh_spaces().await;
            }
        }
    }

    /// Asks the server what else is in the joined spaces, one at a time.
    async fn ask_about_spaces(self: Arc<Self>) {
        loop {
            if timeout(SPACES_AGE, self.ask.notified()).await.is_err() {
                let all = self.spaces.lock().unwrap().joined();
                self.unasked.lock().unwrap().extend(all);
            }
            // Someone arranging a space changes it many times.
            sleep(Duration::from_millis(500)).await;
            while self.link() == Link::Online {
                let Some(id) = self.unasked.lock().unwrap().iter().next().cloned() else { break };
                self.unasked.lock().unwrap().remove(&id);
                match timeout(REMOTE, spaces::ask(&self.client, &id)).await {
                    Ok(Ok(rooms)) => {
                        let news = {
                            let mut spaces = self.spaces.lock().unwrap();
                            let before = spaces.outline.clone();
                            spaces.set_found(&self.client, id, rooms);
                            spaces.outline != before
                        };
                        if news {
                            self.events.conversations_changed(&self.id);
                        }
                    }
                    // It won't answer otherwise before long.
                    Ok(Err(e)) if e.client_api_error_kind().is_some() => {}
                    // Asked again once back online.
                    _ => {
                        self.unasked.lock().unwrap().insert(id);
                        break;
                    }
                }
            }
        }
    }

    /// Follows which threads have unread replies.
    async fn watch_threads(
        self: Arc<Self>,
        mut updates: tokio::sync::broadcast::Receiver<matrix_sdk::sync::RoomUpdates>,
        mut cache: tokio::sync::broadcast::Receiver<matrix_sdk::event_cache::RoomEventCacheGenericUpdate>,
    ) {
        for room in self.client.joined_rooms() {
            self.refresh_threads(room.room_id()).await;
        }
        loop {
            let mut rooms = HashSet::new();
            let mut lost = false;
            let mut wait = Duration::MAX;
            loop {
                tokio::select! {
                    update = updates.recv() => match update {
                        // The SDK announces new messages, but not that threads were read elsewhere.
                        Ok(update) => rooms.extend(update.joined.into_iter().filter(|(_, u)| !u.ephemeral.is_empty()).map(|(id, _)| id)),
                        Err(RecvError::Lagged(_)) => lost = true,
                        Err(RecvError::Closed) => return,
                    },
                    update = cache.recv() => match update {
                        Ok(update) => { rooms.insert(update.room_id); }
                        Err(RecvError::Lagged(_)) => lost = true,
                        Err(RecvError::Closed) => return,
                    },
                    // The SDK counts after it announces.
                    () = sleep(wait) => break,
                }
                if wait == Duration::MAX && (lost || !rooms.is_empty()) {
                    wait = Duration::from_millis(300);
                }
            }
            if lost {
                rooms.extend(self.client.joined_rooms().iter().map(|r| r.room_id().to_owned()));
            }
            for id in rooms {
                self.refresh_threads(&id).await;
            }
        }
    }

    async fn refresh_threads(&self, id: &RoomId) {
        let Some(cache) = self.client.event_cache() else { return };
        let Ok((room, _handles)) = cache.room(id).await else { return };
        let known = self.threads.lock().unwrap().get(id).cloned().unwrap_or_default();
        let mut roots: HashSet<OwnedEventId> = known.keys().cloned().collect();
        roots.extend(room.events().await.unwrap_or_default().iter().filter_map(|e| extract_thread_root(e.raw())));
        let mut threads = HashMap::new();
        for root in roots {
            let Ok(Some(info)) = cache.thread_info(id, &root).await else { continue };
            let count = |n: u64| n.try_into().unwrap_or(u32::MAX);
            threads.insert(
                root,
                ThreadRow {
                    // The message it hangs from may be counted too.
                    unread: count(info.read_receipts.num_unread).min(info.number_of_replies),
                    mentions: count(info.read_receipts.num_mentions).min(info.number_of_replies),
                    read_to: info.read_receipts.latest_active.map(|r| r.event_id),
                },
            );
        }
        let changed: Vec<_> = threads.iter().filter(|(root, t)| known.get(*root) != Some(t)).map(|(root, _)| root.clone()).collect();
        if changed.is_empty() {
            return;
        }
        self.threads.lock().unwrap().insert(id.to_owned(), threads);
        for root in changed {
            self.events.changed(&self.id, &At { room: id.to_owned(), root: Some(root) }.to_string());
        }
        self.events.changed(&self.id, id.as_str());
        self.events.conversations_changed(&self.id);
        self.remember_threads().await;
    }

    /// The SDK can't list the threads it knows, so those with unread replies are noted in its store, for the next start.
    async fn remember_threads(&self) {
        let unread: HashMap<OwnedRoomId, Vec<OwnedEventId>> = self
            .threads
            .lock()
            .unwrap()
            .iter()
            .map(|(id, threads)| {
                (id.clone(), threads.iter().filter(|(_, t)| t.unread > 0).map(|(root, _)| root.clone()).collect::<Vec<_>>())
            })
            .filter(|(_, roots)| !roots.is_empty())
            .collect();
        if let Ok(json) = serde_json::to_vec(&unread) {
            let _ = self.client.state_store().set_custom_value(UNREAD_THREADS, json).await;
        }
    }

    async fn recall_threads(&self) {
        let Ok(Some(json)) = self.client.state_store().get_custom_value(UNREAD_THREADS).await else { return };
        let unread: HashMap<OwnedRoomId, Vec<OwnedEventId>> = serde_json::from_slice(&json).unwrap_or_default();
        *self.threads.lock().unwrap() =
            unread.into_iter().map(|(id, roots)| (id, roots.into_iter().map(|r| (r, ThreadRow::default())).collect())).collect();
    }

    /// Reads one room's row again. Answers whether it changed.
    async fn refresh(&self, id: &RoomId, first_seen: u64) -> bool {
        let row = match self.client.get_room(id) {
            Some(room) if self.listed(&room).await => {
                let known = self.rows.lock().unwrap().get(id).map(|r| r.conversation.activity_ms);
                Some(self.row(&room, known.unwrap_or(first_seen)).await)
            }
            _ => None,
        };
        let mut rows = self.rows.lock().unwrap();
        let before = match &row {
            Some(row) => rows.insert(id.to_owned(), row.clone()),
            None => rows.remove(id),
        };
        before != row
    }

    /// Joined rooms, invites, and rooms someone else put us out of. A joined space is in `spaces`.
    async fn listed(&self, room: &Room) -> bool {
        match room.state() {
            RoomState::Joined => !room.is_space(),
            RoomState::Invited => true,
            RoomState::Knocked => false,
            RoomState::Left | RoomState::Banned => !room.is_space() && put_out(room, &self.me).await.is_some(),
        }
    }

    async fn row(&self, room: &Room, otherwise: u64) -> Row {
        let direct = room.is_direct().await.unwrap_or(false);
        let peer = if direct { peer(room, &self.me).await } else { None };
        let (activity, preview) = match room.latest_event().await {
            LatestEventValue::Remote { timestamp, sender, is_own, profile, content } => {
                let who = if is_own {
                    Some("You".into())
                } else if direct {
                    None
                } else {
                    Some(translate::name(&profile, &sender).unwrap_or_else(|| sender.to_string()))
                };
                (Some(timestamp), translate::preview(&content).map(|p| who.map_or(p.clone(), |w| format!("{w}: {p}"))))
            }
            LatestEventValue::Local { timestamp, content, .. } => {
                (Some(timestamp), translate::preview(&content).map(|p| format!("You: {p}")))
            }
            LatestEventValue::RemoteInvite { inviter, inviter_profile } => (
                None,
                inviter.map(|i| {
                    format!("Invited by {}", translate::name(&inviter_profile, &i).map_or(i.to_string(), |n| format!("{n} ({i})")))
                }),
            ),
            LatestEventValue::None => (None, None),
        };
        let invited = room.state() == RoomState::Invited;
        let levels = room.power_levels().await.ok();
        let may_write = levels.as_ref().is_none_or(|l| l.user_can_send_message(&self.me, MessageLikeEventType::RoomMessage));
        let joined = room.state() == RoomState::Joined;
        let may_invite = levels.as_ref().is_none_or(|l| l.user_can_invite(&self.me));
        let state = if invited {
            ConversationState::Invited
        } else if !joined {
            ConversationState::Ended(put_out(room, &self.me).await.unwrap_or_default())
        } else if room.is_tombstoned() {
            ConversationState::Ended("This room has moved to another one.".into())
        } else if !may_write {
            ConversationState::ReadOnly("You aren't allowed to write here.".into())
        } else {
            ConversationState::Joined
        };
        let security = match room.encryption_state() {
            _ if room.is_space() => "A space: it holds rooms, not messages",
            EncryptionState::Encrypted => ENCRYPTED,
            EncryptionState::NotEncrypted => NOT_ENCRYPTED,
            EncryptionState::Unknown => UNKNOWN,
        };
        // The server's own counts would include threads, and can't tell what is said in encrypted rooms.
        let count = |n: u64| {
            if invited {
                1
            } else if joined {
                n.try_into().unwrap_or(u32::MAX)
            } else {
                0
            }
        };
        let run = levels.as_ref().filter(|_| state == ConversationState::Joined && !direct);
        Row {
            conversation: Conversation {
                id: room.room_id().to_string(),
                name: match room.display_name().await {
                    Ok(RoomDisplayName::Named(name) | RoomDisplayName::Aliased(name)) => name,
                    // A direct chat is called what the other person is.
                    _ if direct => peer.as_ref().and_then(|p| p.1.clone()).unwrap_or_default(),
                    // Made of its members' names, as the specification says.
                    Ok(RoomDisplayName::Calculated(name)) => name,
                    _ => String::new(),
                },
                // `conversations` knows about spaces.
                kind: if direct {
                    Kind::Direct
                } else if room.is_public() == Some(true) {
                    Kind::Channel
                } else {
                    Kind::Group
                },
                peer: peer.map(|p| p.0.to_string()),
                security: security.into(),
                unread: count(room.num_unread_messages()),
                mentions: count(room.num_unread_mentions()),
                unread_threads: 0,
                marked_unread: joined && room.is_marked_unread(),
                activity_ms: activity.map_or(if invited && otherwise == 0 { now_ms() } else { otherwise }, |t| t.0.into()),
                preview,
                can: run.map_or(vec![], |l| group_can(l, &self.me)),
                inviters: levels.as_ref().filter(|_| !direct).and_then(inviters),
                leaving: Leaving::Gone,
                changing: vec![],
                text_only: false,
                disappearing: None,
                state,
                invites: if joined && !direct && !room.is_tombstoned() && may_invite { Invites::Addresses } else { Invites::None },
            },
            rights: Rights {
                write: joined && !room.is_tombstoned() && may_write,
                delete_others: levels.is_some_and(|l| l.user_can_redact_event_of_other(&self.me)),
                threads: true,
            },
        }
    }

    async fn watch_rooms(self: Arc<Self>, mut updates: tokio::sync::broadcast::Receiver<matrix_sdk_base::RoomInfoNotableUpdate>) {
        loop {
            let mut ids = HashSet::new();
            let mut lost = false;
            // One sync response updates many rooms.
            let mut next = updates.recv().await;
            loop {
                match next {
                    Ok(update) => {
                        ids.insert(update.room_id);
                    }
                    Err(RecvError::Lagged(_)) => lost = true,
                    Err(RecvError::Closed) => return,
                }
                match timeout(Duration::from_millis(50), updates.recv()).await {
                    Ok(more) if ids.len() < 500 => next = more,
                    _ => break,
                }
            }
            if lost {
                self.refresh_all(now_ms()).await;
                self.events.conversations_changed(&self.id);
                continue;
            }
            let mut changed = false;
            for id in ids {
                let (rights, new) = {
                    let rows = self.rows.lock().unwrap();
                    (rows.get(&id).map(|r| r.rights), !rows.contains_key(&id))
                };
                changed |= self.refresh(&id, now_ms()).await;
                if new {
                    self.follow(&id).await;
                } else if self.rows.lock().unwrap().get(&id).map(|r| r.rights) != rights {
                    self.events.changed(&self.id, id.as_str());
                }
            }
            if changed {
                self.events.conversations_changed(&self.id);
            }
        }
    }

    async fn watch_session(self: Arc<Self>, mut changes: tokio::sync::broadcast::Receiver<SessionChange>) {
        loop {
            match changes.recv().await {
                Ok(SessionChange::UnknownToken(_)) => {
                    self.set_link(Link::Revoked);
                    self.sync.stop().await;
                    return;
                }
                Err(RecvError::Closed) => return,
                _ => {}
            }
        }
    }

    fn set_link(&self, link: Link) -> bool {
        let mut now = self.link.lock().unwrap();
        if *now == link || *now == Link::Revoked {
            return false;
        }
        *now = link;
        drop(now);
        self.events.accounts_changed();
        self.events.settings_changed();
        true
    }

    async fn watch_link(self: Arc<Self>) {
        let (mut sync, list) = (self.sync.state(), self.sync.room_list_service());
        let mut list = list.state();
        loop {
            use room_list_service::State as List;
            use sync_service::State as Sync;
            if self.link() == Link::Revoked {
                return;
            }
            let state = sync.get();
            let link = match (&state, list.get()) {
                (Sync::Running, List::Running) => Link::Online,
                (Sync::Running | Sync::Idle, _) => Link::Connecting,
                _ => Link::Offline,
            };
            if self.set_link(link) && link == Link::Online {
                let s = self.clone();
                self.spawn(async move { s.back_online().await });
            }
            if matches!(state, Sync::Error(_) | Sync::Terminated) {
                sleep(RETRY).await;
                if self.link() != Link::Revoked {
                    self.sync.start().await;
                }
            }
            tokio::select! {
                Some(_) = sync.next() => {}
                Some(_) = list.next() => {}
                else => return,
            }
        }
    }

    /// Does what had to wait for the server.
    async fn back_online(self: &Arc<Self>) {
        self.client.send_queue().set_enabled(true).await;
        // The SDK keeps the answer, so that chats with messages it can't decrypt open without asking, offline too.
        let client = self.client.clone();
        self.spawn(async move { drop(client.encryption().backups().exists_on_server().await) });
        if self.name.lock().unwrap().is_none()
            && let Ok(Some(name)) = self.client.account().get_display_name().await
        {
            *self.name.lock().unwrap() = Some(name);
            self.events.accounts_changed();
        }
        if self.device_name.lock().unwrap().is_none()
            && let Some(id) = self.client.device_id()
            && let Ok(device) = self.client.send(get_device::v3::Request::new(id.to_owned())).await
        {
            *self.device_name.lock().unwrap() = device.device.display_name;
            self.events.settings_changed();
        }
        self.ask.notify_one();
        let chats: Vec<_> = self.chats.lock().unwrap().values().filter_map(|c| c.get().cloned()).collect();
        for chat in chats {
            self.complete_quotes(&chat);
            if chat.starved.load(Ordering::SeqCst) {
                self.load_older(&chat);
            }
        }
        let read: Vec<_> = self.read.lock().unwrap().iter().filter(|(_, r)| !r.told_server).map(|(at, _)| at.clone()).collect();
        for at in read {
            if let Some(room) = self.client.get_room(&at.room) {
                self.keep_telling_read(&at, &room);
            }
        }
        let marks: Vec<_> = self.marks.lock().unwrap().keys().cloned().collect();
        for room in marks.iter().filter_map(|id| self.client.get_room(id)) {
            self.keep_telling_mark(&room);
        }
    }

    /// The SDK stops a room's queue at the first failure that may pass.
    async fn watch_send_errors(self: Arc<Self>) {
        let mut errors = self.client.send_queue().subscribe_errors();
        loop {
            match errors.recv().await {
                Ok(_) => {
                    sleep(RETRY).await;
                    while errors.try_recv().is_ok() {}
                    if self.link() == Link::Online {
                        self.client.send_queue().set_enabled(true).await;
                    }
                }
                Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => return,
            }
        }
    }

    async fn watch_trust(self: Arc<Self>) {
        let mut verified = self.client.encryption().verification_state();
        let mut recovery = std::pin::pin!(self.client.encryption().recovery().state_stream());
        loop {
            tokio::select! {
                Some(_) = verified.next() => self.events.accounts_changed(),
                Some(_) = recovery.next() => {}
                else => return,
            }
            self.events.settings_changed();
        }
    }
}

/// The level that makes an admin here: with it one decides who may do what. `None` where everybody has it.
fn admin_level(levels: &RoomPowerLevels) -> Option<Int> {
    Some(levels.for_state(StateEventType::RoomPowerLevels)).filter(|level| *level > levels.users_default)
}

/// Matrix has any number of levels. Those between, such as moderators, count as members.
fn role(levels: &RoomPowerLevels, user: &UserId) -> Role {
    if admin_level(levels).is_some_and(|level| levels.for_user(user) >= level) { Role::Admin } else { Role::Member }
}

fn inviters(levels: &RoomPowerLevels) -> Option<Inviters> {
    if levels.invite <= levels.users_default {
        Some(Inviters::Everyone)
    } else {
        admin_level(levels).filter(|level| levels.invite >= *level).map(|_| Inviters::Admins)
    }
}

fn group_can(levels: &RoomPowerLevels, me: &UserId) -> Vec<GroupCan> {
    let rename = levels.user_can_send_state(me, StateEventType::RoomName).then_some(GroupCan::Rename);
    // Nobody can change a level that is above their own.
    let rules = (role(levels, me) == Role::Admin && levels.user_can_invite(me)).then_some(GroupCan::SetInviters);
    rename.into_iter().chain(rules).collect()
}

fn member_can(levels: &RoomPowerLevels, me: &UserId, them: &UserId) -> Vec<MemberCan> {
    if me == them {
        return vec![];
    }
    let role = (admin_level(levels).is_some() && levels.user_can_change_user_power_level(me, them)).then_some(MemberCan::SetRole);
    let remove = levels.user_can_kick_user(me, them).then_some(MemberCan::Remove);
    role.into_iter().chain(remove).collect()
}

/// Whether this is a direct chat `user` invited us to.
async fn invited_by(room: &Room, user: &UserId) -> bool {
    room.is_direct().await.unwrap_or(false) && room.invite_details().await.is_ok_and(|i| i.inviter_id == user)
}

/// The other person in a direct chat, and their name.
async fn peer(room: &Room, me: &UserId) -> Option<(OwnedUserId, Option<String>)> {
    let id = match room.state() {
        RoomState::Invited => room.invite_details().await.ok()?.inviter_id,
        _ => {
            let targets = room.direct_targets();
            let mut others = targets.iter().filter_map(|t| t.as_user_id()).filter(|u| *u != me);
            // With several people there is no other one.
            let first = others.next()?.to_owned();
            if others.next().is_some() {
                return None;
            }
            first
        }
    };
    let member = room.get_member_no_sync(&id).await.ok().flatten();
    let name = member.and_then(|m| translate::real_name(m.display_name(), &id));
    Some((id, name))
}

/// Why we are no longer in a room we had joined, if that was someone else's doing.
async fn put_out(room: &Room, me: &UserId) -> Option<String> {
    let member = room.get_member_no_sync(me).await.ok().flatten()?;
    let MemberEvent::Sync(SyncStateEvent::Original(event)) = &**member.event() else { return None };
    // An invite that was withdrawn leaves nothing to show.
    let was_in = event.unsigned.prev_content.as_ref().is_some_and(|p| p.membership == MembershipState::Join);
    if event.sender == me || !was_in {
        return None;
    }
    Some(match event.content.membership {
        MembershipState::Ban => "You were banned from this room.".into(),
        _ => "You were removed from this room.".into(),
    })
}
