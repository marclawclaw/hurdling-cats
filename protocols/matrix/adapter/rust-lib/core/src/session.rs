//! A logged-in account: its sync, its list of conversations, and the timelines someone has opened.
//! Everything the provider's calls answer is held here in memory; tasks keep it up to date.

use crate::{Events, interface::{contract::*, *}, translate::{self, Keys, Rights}};
use eyeball_im::Vector;
use futures_util::{StreamExt as _, stream};
use matrix_sdk::{
    Client, EncryptionState, Room, RoomMemberships, RoomState, SessionChange,
    encryption::VerificationState,
    room::Receipts,
    ruma::{
        OwnedEventId, OwnedRoomId, OwnedUserId, RoomId, RoomOrAliasId, UserId, MatrixToUri,
        events::{
            MessageLikeEventType,
            room::{member::MembershipState, message::{AddMentions, ForwardThread, ReplacementMetadata, ReplyMetadata, RoomMessageEventContent}},
        },
        matrix_uri::MatrixId,
    },
};
use matrix_sdk_ui::{
    room_list_service, sync_service::{self, SyncService},
    timeline::{EventSendState, EventTimelineItem, LatestEventValue, RoomExt as _, SendTarget, Timeline, TimelineDetails, TimelineItem},
};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{runtime::Handle, sync::{OnceCell, broadcast::error::RecvError, watch}, task::AbortHandle, time::{sleep, timeout}};

/// How long a call may take that needs only this device's own disk.
const LOCAL: Duration = Duration::from_secs(2);
/// For the three calls that wait for the server. The hub gives up after a minute.
const REMOTE: Duration = Duration::from_secs(55);
const RETRY: Duration = Duration::from_secs(10);
const PAGE: u16 = 50;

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
    me: OwnedUserId,
    id: String,
    name: Mutex<Option<String>>,
    events: Arc<dyn Events>,
    rt: Handle,
    link: Mutex<Link>,
    rows: Mutex<HashMap<OwnedRoomId, Row>>,
    chats: Mutex<HashMap<OwnedRoomId, Arc<OnceCell<Arc<Chat>>>>>,
    /// The message each `Send` request made. Held while sending, so a repeated request waits for the first.
    requests: tokio::sync::Mutex<HashMap<(OwnedRoomId, String), String>>,
    read: Mutex<HashMap<OwnedRoomId, Read>>,
    tasks: Mutex<Vec<AbortHandle>>,
}

#[derive(Clone, Debug, PartialEq)]
struct Row {
    conversation: Conversation,
    rights: Rights,
}

/// How far the person has read, until the server's own count catches up.
struct Read {
    event: OwnedEventId,
    timestamp_ms: u64,
    left: u32,
    told_server: bool,
}

struct Chat {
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
}

impl View {
    fn at_start(&self) -> bool {
        self.items.iter().take(3).any(|i| i.is_timeline_start())
    }

    fn position(&self, key: &str) -> Option<usize> {
        self.items.iter().rposition(|i| i.as_event().is_some_and(|e| self.keys.of(e) == key))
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

fn failed(e: impl std::fmt::Display) -> Error {
    Error::new(Code::Failed, e.to_string())
}

fn impossible(what: &str) -> Error {
    Error::new(Code::NotPossible, what)
}

fn no_conversation() -> Error {
    Error::new(Code::NotFound, "no such conversation")
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

impl Session {
    /// Starts syncing an account whose client is logged in. Needs no network.
    pub async fn start(client: Client, events: Arc<dyn Events>) -> std::result::Result<Arc<Self>, String> {
        let me = client.user_id().ok_or("not logged in")?.to_owned();
        let sync = SyncService::builder(client.clone()).with_offline_mode().build().await.map_err(|e| e.to_string())?;
        let s = Arc::new(Self {
            sync, id: me.to_string(), me, name: Mutex::default(), events, rt: Handle::current(),
            link: Mutex::new(Link::Connecting), rows: Mutex::default(), chats: Mutex::default(),
            requests: Default::default(), read: Mutex::default(), tasks: Mutex::default(), client,
        });
        // Subscribed before the first reading, so nothing falls between them.
        let (rooms, sessions) = (s.client.room_info_notable_update_receiver(), s.client.subscribe_to_session_changes());
        s.refresh_all(0).await;
        s.spawn(s.clone().watch_rooms(rooms));
        s.spawn(s.clone().watch_session(sessions));
        s.spawn(s.clone().watch_link());
        s.spawn(s.clone().watch_send_errors());
        s.spawn(s.clone().watch_trust());
        s.sync.start().await;
        Ok(s)
    }

    /// Stops everything. The session stays valid on the server.
    pub async fn stop(&self) {
        for task in self.tasks.lock().unwrap().drain(..) {
            task.abort();
        }
        self.chats.lock().unwrap().clear();
        self.sync.stop().await;
    }

    fn spawn(&self, work: impl Future<Output = ()> + Send + 'static) {
        let mut tasks = self.tasks.lock().unwrap();
        tasks.retain(|t| !t.is_finished());
        tasks.push(self.rt.spawn(work).abort_handle());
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
            Link::Online if self.verified() == Some(false) =>
                AccountState::Attention("This device isn't verified: enter your recovery key.".into()),
            Link::Online => AccountState::Online,
        };
        Account { id: self.id.clone(), address: self.id.clone(), name: self.name.lock().unwrap().clone(), state }
    }

    pub fn conversations(&self) -> Vec<Conversation> {
        let rows = self.rows.lock().unwrap();
        let read = self.read.lock().unwrap();
        rows.iter().map(|(id, row)| {
            let mut c = row.conversation.clone();
            if let Some(read) = read.get(id).filter(|r| c.activity_ms <= r.timestamp_ms) {
                c.unread = c.unread.min(read.left);
            }
            c
        }).collect()
    }

    pub fn members(&self, conversation: &str) -> Result<Vec<Sender>> {
        let (room, _) = self.room(conversation)?;
        let members = self.local(async { room.members_no_sync(RoomMemberships::ACTIVE).await.map_err(failed) })?;
        if !room.are_members_synced() && room.state() == RoomState::Joined {
            let s = self.events.clone();
            let account = self.id.clone();
            self.spawn(async move {
                if room.sync_members().await.is_ok() {
                    s.changed(&account, room.room_id().as_str());
                }
            });
        }
        Ok(members.iter().map(|m| Sender {
            address: m.user_id().to_string(),
            name: m.display_name().map(Into::into),
            me: m.user_id() == self.me,
        }).collect())
    }

    pub fn window(self: &Arc<Self>, conversation: &str, before: Option<&str>, limit: u32) -> Result<Window> {
        let (room, row) = self.room(conversation)?;
        if room.state() != RoomState::Joined {
            return match before {
                Some(_) => Err(Error::new(Code::NotFound, "no such message")),
                None => Ok(Window { messages: vec![], older: Older::Start }),
            };
        }
        let chat = self.chat(&room)?;
        let limit = limit.clamp(1, MAX_WINDOW) as usize;
        let view = chat.view.lock().unwrap();
        let end = match before {
            Some(key) => view.position(key).ok_or_else(|| Error::new(Code::NotFound, "no such message"))?,
            None => view.items.len(),
        };
        let held: Vec<usize> = (0..end).filter(|&i| view.items[i].as_event().is_some()).collect();
        let first = held.len().saturating_sub(limit);
        let at_start = view.at_start();
        if first < limit && !at_start {
            self.load_older(&room, &chat);
        }
        if held.is_empty() && !at_start {
            return Err(Error::new(Code::Unavailable, "Older messages are still loading."));
        }
        let range = held.get(first).copied().unwrap_or(end)..end;
        Ok(Window {
            messages: translate::messages(view.items.iter(), range, &view.keys, &self.me, row.rights),
            older: if first > 0 || !at_start { Older::More } else { Older::Start },
        })
    }

    pub fn act(self: &Arc<Self>, conversation: &str, action: Action) -> Result<Option<String>> {
        let (room, row) = self.room(conversation)?;
        if room.state() != RoomState::Joined {
            return Err(match action {
                Action::Send { .. } => impossible("Accept the invite first."),
                _ => Error::new(Code::NotFound, "no such message"),
            });
        }
        let chat = self.chat(&room)?;
        let find = |key: &str| chat.view.lock().unwrap().get(key);
        let allowed = |item: &TimelineItem, can: Can| {
            let ev = item.as_event().expect("found by its key");
            if translate::can(ev, row.rights).contains(&can) { Ok(ev.clone()) } else { Err(impossible("This can't be done to that message.")) }
        };
        match action {
            Action::Send { text, reply_to, request } => {
                if text.trim().is_empty() {
                    return Err(Error::new(Code::Invalid, "The message is empty."));
                }
                let reply_to = reply_to.map(|key| find(&key)).transpose()?;
                let at = (room.room_id().to_owned(), request);
                return self.local(async {
                    let mut requests = self.requests.lock().await;
                    if let Some(key) = requests.get(&at) {
                        return Ok(Some(key.clone()));
                    }
                    if !row.rights.write {
                        return Err(impossible("You can't write here."));
                    }
                    let mut content = RoomMessageEventContent::text_plain(text);
                    if let Some(item) = &reply_to {
                        let ev = allowed(item, Can::Reply)?;
                        let thread = ev.content().thread_root().map(matrix_sdk::ruma::events::relation::Thread::without_fallback);
                        let id = ev.event_id().expect("only sent messages offer a reply");
                        content = content.make_reply_to(ReplyMetadata::new(id, ev.sender(), thread.as_ref()), ForwardThread::Yes, AddMentions::Yes);
                    }
                    let key = chat.timeline.send(content.into()).await.map_err(failed)?.transaction_id().to_string();
                    requests.insert(at, key.clone());
                    drop(requests);
                    chat.until(|v| v.position(&key).is_some()).await;
                    Ok(Some(key))
                });
            }
            Action::Retry { key } => {
                let item = find(&key)?;
                let ev = item.as_event().expect("found by its key");
                if !matches!(ev.send_state(), Some(EventSendState::SendingFailed { is_recoverable: false, .. })) {
                    return Err(impossible("This message didn't fail."));
                }
                let id = ev.identifier();
                self.run(&chat, move |c| async move { c.timeline.retry_send(&id, SendTarget::Event).await.map(drop) },
                    |v| v.get(&key).is_ok_and(|i| !matches!(i.as_event().and_then(|e| e.send_state()),
                        Some(EventSendState::SendingFailed { is_recoverable: false, .. }))))?;
            }
            Action::Edit { key, text } => {
                let ev = allowed(&*find(&key)?, Can::Edit)?;
                if text.trim().is_empty() {
                    return Err(Error::new(Code::Invalid, "The message is empty."));
                }
                let content = RoomMessageEventContent::text_plain(&text);
                let id = ev.identifier();
                self.run(&chat, move |c| async move {
                    match ev.event_id() {
                        // Timeline::edit may ask the server for the original first.
                        Some(event) => c.timeline.send(content.make_replacement(ReplacementMetadata::new(event.to_owned(), None)).into()).await.map(drop),
                        None => c.timeline.edit(&id, matrix_sdk::room::edit::EditedContent::RoomMessage(content.into())).await,
                    }
                }, |v| v.get(&key).is_ok_and(|i| i.as_event().and_then(|e| e.content().as_message()).is_some_and(|m| m.body() == text)))?;
            }
            Action::Delete { key } => {
                let id = allowed(&*find(&key)?, Can::Delete)?.identifier();
                self.run(&chat, move |c| async move { c.timeline.redact(&id, None).await },
                    |v| v.get(&key).is_err() || v.get(&key).is_ok_and(|i| i.as_event().is_some_and(|e| e.content().is_redacted())))?;
            }
            Action::React { key, emoji, on } => {
                let ev = allowed(&*find(&key)?, Can::React)?;
                if emoji.is_empty() {
                    return Err(Error::new(Code::Invalid, "No emoji was given."));
                }
                let mine = |ev: &EventTimelineItem, me: &UserId, emoji: &str| ev.reactions().get(emoji).is_some_and(|who| who.contains_key(me));
                if mine(&ev, &self.me, &emoji) != on {
                    let (id, me, wanted) = (ev.identifier(), self.me.clone(), emoji.clone());
                    self.run(&chat, move |c| async move {
                        // Taking away one that is just being sent does nothing: it has to be tried again after.
                        for _ in 0..20 {
                            let now = c.timeline.items().await.iter().filter_map(|i| i.as_event()).find(|e| e.identifier() == id).map(|e| mine(e, &me, &wanted));
                            if now.is_none_or(|now| now == on) {
                                break;
                            }
                            c.timeline.toggle_reaction(&id, &wanted).await?;
                            sleep(Duration::from_millis(250)).await;
                        }
                        Ok(())
                    }, |v| v.get(&key).is_ok_and(|i| i.as_event().is_some_and(|e| mine(e, &self.me, &emoji) == on)))?;
                }
            }
            Action::MarkRead { key } => self.mark_read(&room, &chat, &key)?,
        }
        Ok(None)
    }

    pub fn open_chat(&self, address: &str) -> Result<String> {
        let address = address.trim();
        let invalid = || Error::new(Code::Invalid, "That isn't a Matrix address: it looks like @user:server or #room:server.");
        let target = match MatrixToUri::parse(address) {
            Ok(uri) => match uri.id() {
                MatrixId::User(u) => u.to_string(),
                MatrixId::Room(r) => r.to_string(),
                MatrixId::RoomAlias(r) => r.to_string(),
                _ => return Err(invalid()),
            },
            Err(_) => address.to_owned(),
        };
        self.remote(async {
            let room = if target.starts_with('@') {
                let user = UserId::parse(&target).map_err(|_| invalid())?;
                if user == self.me {
                    return Err(Error::new(Code::Invalid, "That is your own address."));
                }
                let invite = stream::iter(self.client.invited_rooms())
                    .filter(|r| { let (r, user) = (r.clone(), user.clone()); Box::pin(async move { invited_by(&r, &user).await }) })
                    .next().await;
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
                let via: Vec<_> = room.server_name().map(ToOwned::to_owned).into_iter().collect();
                self.client.join_room_by_id_or_alias(&room, &via).await.map_err(failed)?
            };
            Ok(room.room_id().to_string())
        }).inspect(|id| self.refresh_now(id))
    }

    pub fn accept_invite(&self, conversation: &str) -> Result<()> {
        let (room, _) = self.room(conversation)?;
        if room.state() != RoomState::Invited {
            return Err(impossible("There is no invite here."));
        }
        self.remote(async { room.join().await.map_err(failed) })?;
        self.refresh_now(conversation);
        Ok(())
    }

    pub fn leave(&self, conversation: &str) -> Result<()> {
        let (room, _) = self.room(conversation)?;
        self.remote(async { room.leave().await.map_err(failed) })?;
        self.chats.lock().unwrap().remove(room.room_id());
        self.refresh_now(conversation);
        Ok(())
    }

    fn room(&self, conversation: &str) -> Result<(Room, Row)> {
        let id = RoomId::parse(conversation).map_err(|_| no_conversation())?;
        let row = self.rows.lock().unwrap().get(&id).cloned().ok_or_else(no_conversation)?;
        Ok((self.client.get_room(&id).ok_or_else(no_conversation)?, row))
    }

    /// The room's timeline, kept from its first use on.
    fn chat(self: &Arc<Self>, room: &Room) -> Result<Arc<Chat>> {
        let cell = self.chats.lock().unwrap().entry(room.room_id().to_owned()).or_default().clone();
        if let Some(chat) = cell.get() {
            return Ok(chat.clone());
        }
        let (s, room) = (self.clone(), room.clone());
        // On its own, so that it finishes even if this call can't wait for it.
        let opening = self.rt.spawn(async move {
            let chat = cell.get_or_try_init(|| s.open(&room)).await.cloned();
            s.events.changed(&s.id, room.room_id().as_str());
            chat
        });
        self.local(async { opening.await.map_err(failed)? })
    }

    async fn open(self: &Arc<Self>, room: &Room) -> Result<Arc<Chat>> {
        let timeline = room.timeline().await.map_err(failed)?;
        let (items, mut changes) = timeline.subscribe().await;
        let mut keys = Keys::default();
        items.iter().for_each(|i| keys.learn(i));
        let chat = Arc::new(Chat {
            timeline, view: Mutex::new(View { items, keys }), moved: watch::Sender::new(()),
            loading: false.into(), starved: false.into(),
        });
        let (s, watched, id) = (self.clone(), chat.clone(), room.room_id().to_owned());
        self.spawn(async move {
            s.complete_quotes(&watched);
            s.take_back_refused(&watched);
            while let Some(diffs) = changes.next().await {
                {
                    let mut view = watched.view.lock().unwrap();
                    for diff in diffs {
                        use eyeball_im::VectorDiff::*;
                        match &diff {
                            Append { values } | Reset { values } => values.iter().for_each(|i| view.keys.learn(i)),
                            PushFront { value } | PushBack { value } | Insert { value, .. } | Set { value, .. } => view.keys.learn(value),
                            _ => {}
                        }
                        diff.apply(&mut view.items);
                    }
                }
                watched.moved.send_replace(());
                s.complete_quotes(&watched);
                s.take_back_refused(&watched);
                s.events.changed(&s.id, id.as_str());
            }
        });
        let (s, watched, room) = (self.clone(), chat.clone(), room.clone());
        self.spawn(async move {
            // A subscribed room syncs whole, not just its newest message.
            let open: Vec<_> = s.chats.lock().unwrap().keys().cloned().collect();
            s.sync.room_list_service().set_room_subscriptions(&open.iter().map(|id| &**id).collect::<Vec<_>>()).await;
            if !room.are_members_synced() {
                watched.timeline.fetch_members().await;
            }
        });
        Ok(chat)
    }

    /// Fetches the messages that replies quote and that aren't held.
    fn complete_quotes(self: &Arc<Self>, chat: &Arc<Chat>) {
        let missing: Vec<OwnedEventId> = chat.view.lock().unwrap().items.iter()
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

    fn load_older(self: &Arc<Self>, room: &Room, chat: &Arc<Chat>) {
        if chat.loading.swap(true, Ordering::SeqCst) {
            return;
        }
        let (s, chat, id) = (self.clone(), chat.clone(), room.room_id().to_owned());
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
            if arrived {
                s.events.changed(&s.id, id.as_str());
            }
        });
    }

    fn mark_read(self: &Arc<Self>, room: &Room, chat: &Chat, key: &str) -> Result<()> {
        let read = {
            let view = chat.view.lock().unwrap();
            let at = view.position(key).ok_or_else(|| Error::new(Code::NotFound, "no such message"))?;
            // The message itself may still be on its way out.
            let Some(ev) = view.items.iter().take(at + 1).rev().filter_map(|i| i.as_event()).find(|e| e.event_id().is_some()) else { return Ok(()) };
            let later = view.items.iter().skip(at + 1).filter_map(|i| i.as_event());
            Read {
                event: ev.event_id().expect("just checked").to_owned(),
                timestamp_ms: view.items.iter().filter_map(|i| i.as_event()).map(|e| e.timestamp().0.into()).max().unwrap_or(0),
                left: later.filter(|e| !e.is_own() && e.content().is_message()).count() as u32,
                told_server: false,
            }
        };
        self.read.lock().unwrap().insert(room.room_id().to_owned(), read);
        self.events.conversations_changed(&self.id);
        let (s, room) = (self.clone(), room.clone());
        self.spawn(async move { s.tell_read(&room).await });
        Ok(())
    }

    async fn tell_read(&self, room: &Room) {
        let pending = |s: &Self| s.read.lock().unwrap().get(room.room_id()).filter(|r| !r.told_server).map(|r| r.event.clone());
        let Some(event) = pending(self) else { return };
        let receipts = Receipts::new().fully_read_marker(event.clone()).public_read_receipt(event.clone());
        if room.send_multiple_receipts(receipts).await.is_ok() {
            if room.is_marked_unread() {
                let _ = room.set_unread_flag(false).await;
            }
            if let Some(read) = self.read.lock().unwrap().get_mut(room.room_id()).filter(|r| r.event == event) {
                read.told_server = true;
            }
        }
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
        self.rt.block_on(async { timeout(LOCAL, work).await }).unwrap_or_else(|_| Err(Error::new(Code::Unavailable, "Still loading.")))
    }

    fn remote<T>(&self, work: impl Future<Output = Result<T>>) -> Result<T> {
        self.rt.block_on(async { timeout(REMOTE, work).await })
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
        stream::iter(&rooms).for_each_concurrent(16, |r| async { self.refresh(r.room_id(), first_seen).await; }).await;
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

    /// Reads one room's row again. Answers whether it changed.
    async fn refresh(&self, id: &RoomId, first_seen: u64) -> bool {
        let row = match self.client.get_room(id) {
            Some(room) if matches!(room.state(), RoomState::Joined | RoomState::Invited) && !room.is_space() => {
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

    async fn row(&self, room: &Room, otherwise: u64) -> Row {
        let direct = room.is_direct().await.unwrap_or(false);
        let (activity, preview) = match room.latest_event().await {
            LatestEventValue::Remote { timestamp, sender, is_own, profile, content } => {
                let who = if is_own { Some("You".into()) } else if direct { None } else { Some(translate::name(&profile).unwrap_or_else(|| sender.to_string())) };
                (Some(timestamp), translate::preview(&content).map(|p| who.map_or(p.clone(), |w| format!("{w}: {p}"))))
            }
            LatestEventValue::Local { timestamp, content, .. } => (Some(timestamp), translate::preview(&content).map(|p| format!("You: {p}"))),
            LatestEventValue::RemoteInvite { inviter, inviter_profile } =>
                (None, inviter.map(|i| format!("Invited by {}", translate::name(&inviter_profile).map_or(i.to_string(), |n| format!("{n} ({i})"))))),
            LatestEventValue::None => (None, None),
        };
        let invited = room.state() == RoomState::Invited;
        let levels = room.power_levels().await.ok();
        let may_write = levels.as_ref().is_none_or(|l| l.user_can_send_message(&self.me, MessageLikeEventType::RoomMessage));
        let state = if invited {
            ConversationState::Invited
        } else if room.is_tombstoned() {
            ConversationState::ReadOnly("This room has moved to another one.".into())
        } else if !may_write {
            ConversationState::ReadOnly("You aren't allowed to write here.".into())
        } else {
            ConversationState::Joined
        };
        let security = match room.encryption_state() {
            EncryptionState::Encrypted => "End-to-end encrypted",
            EncryptionState::NotEncrypted => "Not encrypted: the servers can read it",
            EncryptionState::Unknown => "Not known yet whether this is encrypted",
        };
        let unread = room.num_unread_messages().max(room.unread_notification_counts().notification_count).max(room.is_marked_unread().into());
        Row {
            conversation: Conversation {
                id: room.room_id().to_string(),
                name: room.display_name().await.map(|n| n.to_string()).unwrap_or_default(),
                direct,
                security: security.into(),
                unread: if invited { 1 } else { unread.try_into().unwrap_or(u32::MAX) },
                activity_ms: activity.map_or(if invited && otherwise == 0 { now_ms() } else { otherwise }, |t| t.0.into()),
                preview,
                state,
            },
            rights: Rights {
                write: !invited && !room.is_tombstoned() && may_write,
                delete_others: levels.is_some_and(|l| l.user_can_redact_event_of_other(&self.me)),
            },
        }
    }

    async fn watch_rooms(self: Arc<Self>, mut updates: tokio::sync::broadcast::Receiver<matrix_sdk_base::RoomInfoNotableUpdate>) {
        loop {
            let mut ids = std::collections::HashSet::new();
            let mut lost = false;
            // One sync response updates many rooms.
            let mut next = updates.recv().await;
            loop {
                match next {
                    Ok(update) => { ids.insert(update.room_id); }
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
                let (rights, new) = { let rows = self.rows.lock().unwrap(); (rows.get(&id).map(|r| r.rights), !rows.contains_key(&id)) };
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
                self.sync.start().await;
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
        if self.name.lock().unwrap().is_none() && let Ok(Some(name)) = self.client.account().get_display_name().await {
            *self.name.lock().unwrap() = Some(name);
            self.events.accounts_changed();
        }
        let chats: Vec<_> = self.chats.lock().unwrap().iter().filter_map(|(id, c)| Some((id.clone(), c.get()?.clone()))).collect();
        for (id, chat) in chats {
            let Some(room) = self.client.get_room(&id) else { continue };
            self.complete_quotes(&chat);
            if chat.starved.load(Ordering::SeqCst) {
                self.load_older(&room, &chat);
            }
        }
        let unread: Vec<_> = self.read.lock().unwrap().keys().cloned().collect();
        for room in unread.iter().filter_map(|id| self.client.get_room(id)) {
            self.tell_read(&room).await;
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

/// Whether this is a direct chat `user` invited us to.
async fn invited_by(room: &Room, user: &UserId) -> bool {
    room.is_direct().await.unwrap_or(false)
        && room.invite_details().await.is_ok_and(|i| i.inviter_id == user)
}
