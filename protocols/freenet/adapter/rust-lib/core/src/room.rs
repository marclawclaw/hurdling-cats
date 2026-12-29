//! One River room as we hold it: its state, merged from the node's and ours by River's own rules, and our key to it.
//! Nothing here waits or touches a disk.

use crate::interface::{Body, Sent};
use ed25519_dalek::{SigningKey, VerifyingKey};
use freenet_scaffold::ComposableState as _;
use freenet_stdlib::prelude::ContractKey;
use river_core::{
    ChatRoomStateV1 as State, SignedTime,
    ecies::{decrypt_with_symmetric_key, encrypt_with_symmetric_key, generate_room_secret, seal_bytes, unseal_bytes_with_secrets},
    invitation::{Invitation, invitation_text_from_paste},
    key_derivation::derive_room_secret,
    mention,
    migration::{LEGACY_ROOM_CONTRACT_CODE_HASHES, contract_key_for_code_hash},
    pq_kem::published_kem_public_key,
    pq_secrets::{held_secrets, owner_distribution},
    room_state::{
        ChatRoomParametersV1, ChatRoomStateV1Delta as Delta,
        configuration::{AuthorizedConfigurationV1, Configuration, new_room_refusal},
        content::*,
        member::{AuthorizedMember, Member, MemberId, MembersDelta},
        member_info::{AuthorizedMemberInfo, MemberInfo, PLACEHOLDER_NICKNAME},
        message::{AuthorizedMessageV1, MessageId, MessageV1, RoomMessageBody},
        privacy::{PrivacyMode, RoomCipherSpec, RoomDisplayMetadata, SealedBytes},
        secret::{AuthorizedSecretVersionRecord, SecretVersionRecordV1, SecretsDelta},
        upgrade::OptionalUpgradeV1,
    },
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    sync::LazyLock,
    time::Duration,
};

/// River's room contract. Its hash is a part of every room's address. See river/README.md.
pub const CONTRACT: &[u8] = include_bytes!("../river/room_contract.wasm");
pub static GENERATION: LazyLock<Generation> = LazyLock::new(|| *blake3::hash(CONTRACT).as_bytes());
/// River's own app, which has the same address on every node.
const RIVER: &str = "http://127.0.0.1:7509/v1/contract/web/raAqMhMG7KUpXBU2SxgCQ3Vh4PYjttxdSWd9ftV7RLv/?invitation=";

/// The hash of the room contract that a room was last seen under.
pub type Generation = [u8; 32];
type Secrets = HashMap<u32, [u8; 32]>;

/// Something we do in a room. River has a signed message for each.
#[derive(Clone, Serialize, Deserialize)]
pub enum Act {
    Join,
    Say { text: String, reply: Option<Reply> },
    Edit { target: MessageId, text: String },
    Delete { target: MessageId },
    React { target: MessageId, emoji: String, on: bool },
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Reply {
    pub to: MessageId,
    pub name: String,
    pub preview: String,
}

/// One of our messages that the node isn't known to hold yet. It is in our copy of the state already.
#[derive(Clone, Serialize, Deserialize)]
struct Pending {
    id: MessageId,
    time: SignedTime,
    act: Act,
    /// The node was given it, so it may be out. It can be given again, as the same message counts once.
    handed: bool,
}

/// All that is kept of a room, besides its messages.
#[derive(Serialize, Deserialize)]
struct Saved {
    owner: VerifyingKey,
    key: SigningKey,
    /// Our membership and those of whoever invited us, up to the owner. Empty for the owner.
    chain: Vec<AuthorizedMember>,
    invited_with: BTreeMap<u32, [u8; 32]>,
    state: State,
    pending: Vec<Pending>,
    /// For the owner of a private room: who was in it when its secret was last changed.
    sealed_for: BTreeSet<MemberId>,
    generation: Generation,
    /// The last known names, as a member who says nothing for long is dropped from the state.
    names: BTreeMap<MemberId, String>,
}

pub struct Room {
    saved: Saved,
    secrets: Secrets,
    standing: Standing,
}

/// Whether we may write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    Writes,
    /// The room's secret was changed before we came, and its owner's app has yet to hand us the new one.
    Locked,
    Removed,
    Full,
}

/// A message as it shows.
pub struct View {
    pub id: MessageId,
    pub time: SignedTime,
    pub author: MemberId,
    pub body: Body,
    pub edited: bool,
    pub reply: Option<MessageId>,
    pub reactions: BTreeMap<String, BTreeSet<MemberId>>,
    pub mentions_me: bool,
}

/// An edit, deletion or reaction to a message that the state no longer has.
pub struct Late {
    pub by: MemberId,
    pub act: Act,
}

/// What became of our own messages.
#[derive(Default)]
pub struct Arrived {
    /// A new one, and the request that it answers.
    pub asked: Option<(MessageId, String)>,
    pub confirmed: Vec<MessageId>,
    pub lost: Vec<(MessageId, Sent)>,
    /// Those that were signed again, and their new ids.
    pub renamed: Vec<(MessageId, MessageId)>,
}

pub fn cbor(value: &impl Serialize) -> Vec<u8> {
    let mut out = Vec::new();
    ciborium::into_writer(value, &mut out).expect("River's types can always be written");
    out
}

/// The invitation in what a person pasted: River's link, or the code alone. Never says what was pasted.
pub fn read_invitation(pasted: &str) -> Option<Invitation> {
    Invitation::from_encoded_string(&invitation_text_from_paste(pasted)).ok()
}

pub fn id_of(owner: &VerifyingKey) -> String {
    bs58::encode(owner.as_bytes()).into_string()
}

/// The room's address under a room contract, and those under the contracts before ours, newest first.
pub fn address(owner: &VerifyingKey, generation: &Generation) -> ContractKey {
    contract_key_for_code_hash(owner, generation)
}
pub fn earlier() -> impl Iterator<Item = &'static Generation> {
    LEGACY_ROOM_CONTRACT_CODE_HASHES.iter().rev()
}

/// Reads a state that a node gave, if it is this owner's room.
pub fn read_state(owner: &VerifyingKey, bytes: &[u8]) -> Option<State> {
    let state: State = ciborium::from_reader(bytes).ok()?;
    state.configuration.verify_signature(owner).is_ok().then_some(state)
}

impl Act {
    fn target(&mut self) -> Option<&mut MessageId> {
        match self {
            Act::Join => None,
            Act::Say { reply, .. } => reply.as_mut().map(|r| &mut r.to),
            Act::Edit { target, .. } | Act::Delete { target } | Act::React { target, .. } => Some(target),
        }
    }

    fn encode(&self) -> (u32, u32, Vec<u8>) {
        let action = |a: ActionContentV1| (CONTENT_TYPE_ACTION, ACTION_CONTENT_VERSION, a.encode());
        match self.clone() {
            Act::Join => (CONTENT_TYPE_EVENT, EVENT_CONTENT_VERSION, EventContentV1::join().encode()),
            Act::Say { text, reply: None } => (CONTENT_TYPE_TEXT, TEXT_CONTENT_VERSION, TextContentV1::new(text).encode()),
            Act::Say { text, reply: Some(r) } => {
                (CONTENT_TYPE_REPLY, REPLY_CONTENT_VERSION, ReplyContentV1::new(text, r.to, r.name, r.preview).encode())
            }
            Act::Edit { target, text } => action(ActionContentV1::edit(target, text)),
            Act::Delete { target } => action(ActionContentV1::delete(target)),
            Act::React { target, emoji, on: true } => action(ActionContentV1::reaction(target, emoji)),
            Act::React { target, emoji, on: false } => action(ActionContentV1::remove_reaction(target, emoji)),
        }
    }

    fn decode(a: &ActionContentV1) -> Option<Act> {
        let target = a.target.clone();
        match a.action_type {
            ACTION_TYPE_EDIT => Some(Act::Edit { target, text: a.edit_payload()?.new_text }),
            ACTION_TYPE_DELETE => Some(Act::Delete { target }),
            ACTION_TYPE_REACTION => Some(Act::React { target, emoji: a.reaction_payload()?.emoji, on: true }),
            ACTION_TYPE_REMOVE_REACTION => Some(Act::React { target, emoji: a.reaction_payload()?.emoji, on: false }),
            _ => None,
        }
    }
}

impl Room {
    fn new(saved: Saved) -> Room {
        let mut room = Room { saved, secrets: Secrets::new(), standing: Standing::Writes };
        room.refresh();
        room
    }

    /// Makes a private room. It is only here until a node is given it.
    pub fn create(name: &str, nick: &str) -> Result<Room, String> {
        let key = SigningKey::from_bytes(&rand::random());
        let owner = key.verifying_key();
        let params = ChatRoomParametersV1 { owner };
        if let Some(why) = new_room_refusal(&params, name, nick) {
            return Err(why);
        }
        let secret = generate_room_secret();
        let mut state = State::default();
        let record = SecretVersionRecordV1 { version: 0, cipher_spec: RoomCipherSpec::Aes256Gcm, created_at: SignedTime::now() };
        state.secrets.versions.push(AuthorizedSecretVersionRecord::new(record, &key));
        let configuration = Configuration {
            owner_member_id: owner.into(),
            privacy_mode: PrivacyMode::Private,
            display: RoomDisplayMetadata { name: seal_bytes(name.as_bytes(), &secret, 0), description: None },
            ..Default::default()
        };
        state.configuration = AuthorizedConfigurationV1::new(configuration, &key);
        let info = MemberInfo {
            member_id: owner.into(),
            version: 0,
            preferred_nickname: seal_bytes(nick.as_bytes(), &secret, 0),
            deputies: vec![],
            kem_public_key: published_kem_public_key(&key),
        };
        state.member_info.member_info.push(AuthorizedMemberInfo::new(info, &key));
        let sealed = owner_distribution(&key, &state, Some((0, &secret)), &BTreeSet::new());
        state.secrets.member_key_wraps.extend(sealed.wraps);
        state.secrets.encrypted_secrets_v2.extend(sealed.blobs);
        Ok(Room::new(Saved {
            owner,
            key,
            chain: vec![],
            invited_with: [(0, secret)].into(),
            state: state.normalized(&params)?,
            pending: vec![],
            sealed_for: BTreeSet::new(),
            generation: *GENERATION,
            names: BTreeMap::new(),
        }))
    }

    /// Takes an invitation to a room whose state is known, and is about to say so there.
    pub fn accept(invitation: Invitation, state: State, generation: Generation, nick: &str) -> Result<Room, String> {
        let invitee = invitation.invitee.member.id();
        // Whoever has an invitation has the key in it. With one key, two people would write as one.
        if state.members.members.iter().any(|m| m.member.id() == invitee) {
            return Err("Somebody has already used this invitation. Ask for a new one.".into());
        }
        let mut room = Room::new(Saved {
            owner: invitation.room,
            key: invitation.invitee_signing_key,
            chain: vec![invitation.invitee],
            invited_with: invitation.room_secrets.into_iter().collect(),
            state,
            pending: vec![],
            sealed_for: BTreeSet::new(),
            generation,
            names: BTreeMap::new(),
        });
        let inviters = room.saved.state.members.get_invite_chain(&room.saved.chain[0], &room.params());
        room.saved.chain.extend(inviters.map_err(|_| "Whoever made this invitation is not in the room any more.")?);
        room.refresh();
        room.act(Act::Join, nick)?;
        Ok(room)
    }

    pub fn load(bytes: &[u8]) -> Result<Room, String> {
        ciborium::from_reader(bytes).map(Room::new).map_err(|_| "a room can't be read".into())
    }

    pub fn save(&self) -> Vec<u8> {
        cbor(&self.saved)
    }

    // What it shows.

    pub fn owner(&self) -> VerifyingKey {
        self.saved.owner
    }

    pub fn me(&self) -> MemberId {
        self.saved.key.verifying_key().into()
    }

    fn mine(&self) -> bool {
        self.saved.key.verifying_key() == self.saved.owner
    }

    pub fn private(&self) -> bool {
        self.saved.state.configuration.configuration.privacy_mode == PrivacyMode::Private
    }

    pub fn standing(&self) -> Standing {
        self.standing
    }

    pub fn generation(&self) -> Generation {
        self.saved.generation
    }

    pub fn name(&self) -> Option<String> {
        self.unseal(&self.saved.state.configuration.configuration.display.name)
    }

    pub fn name_of(&self, member: MemberId) -> Option<String> {
        self.saved.names.get(&member).cloned()
    }

    /// The owner, who is never among River's members, and the rest.
    pub fn members(&self) -> Vec<MemberId> {
        std::iter::once(self.saved.owner.into()).chain(self.saved.state.members.members.iter().map(|m| m.member.id())).collect()
    }

    /// The messages the state still has. Only those can be changed.
    pub fn held(&self) -> HashSet<MessageId> {
        self.saved.state.recent_messages.messages.iter().map(|m| m.id()).collect()
    }

    pub fn is_pending(&self, id: &MessageId) -> bool {
        self.saved.pending.iter().any(|p| p.id == *id)
    }

    pub fn joining(&self) -> bool {
        !self.present() || self.saved.pending.iter().any(|p| matches!(p.act, Act::Join))
    }

    /// Whether every new message pushes out the oldest.
    pub fn full(&self) -> bool {
        let counts = |m: &&AuthorizedMessageV1| !m.message.content.is_event();
        let messages = self.saved.state.recent_messages.messages.iter().filter(counts).count();
        messages >= self.saved.state.configuration.configuration.max_recent_messages
    }

    /// The messages the state has, oldest first, with their edits, deletions and reactions.
    pub fn views(&self) -> Vec<View> {
        let recent = &self.saved.state.recent_messages;
        let view = |m: &AuthorizedMessageV1| {
            let id = m.id();
            let content = self.open(&m.message.content);
            let text = |t: &str| recent.effective_text(m).unwrap_or_else(|| t.into());
            let mut mentions_me = false;
            let mut say = |t: &str| {
                let t = text(t);
                mentions_me = mention::contains_mention_of(&t, self.me());
                Body::text(self.with_names(&t))
            };
            let body = match &content {
                _ if recent.is_deleted(&id) => Body::Deleted,
                None => Body::Locked,
                Some(DecodedContent::Text(t)) => say(&t.text),
                Some(DecodedContent::Reply(r)) => say(&r.text),
                Some(c @ DecodedContent::Event(_)) => {
                    let author = m.message.author;
                    let who = if author == self.me() { "You".into() } else { self.name_of(author).unwrap_or(author.to_string()) };
                    Body::Notice(format!("{who} {}", c.to_display_string()))
                }
                Some(c) => Body::Unsupported(c.to_display_string()),
            };
            let deleted = body == Body::Deleted;
            View {
                time: m.message.time,
                author: m.message.author,
                edited: recent.is_edited(&id),
                reply: match content {
                    Some(DecodedContent::Reply(r)) if !deleted => Some(r.target_message_id),
                    _ => None,
                },
                reactions: (recent.reactions(&id).into_iter().flatten().filter(|_| !deleted))
                    .map(|(emoji, who)| (emoji.clone(), who.iter().copied().collect()))
                    .collect(),
                mentions_me,
                body,
                id,
            }
        };
        recent.messages.iter().filter(|m| !m.message.content.is_action()).map(view).collect()
    }

    /// What was done to messages that only our archive still has, oldest first.
    pub fn late(&self) -> Vec<Late> {
        let here = self.held();
        (self.saved.state.recent_messages.messages.iter().filter(|m| m.message.content.is_action()))
            .filter_map(|m| match self.open(&m.message.content)? {
                DecodedContent::Action(a) if !here.contains(&a.target) => Some(Late { by: m.message.author, act: Act::decode(&a)? }),
                _ => None,
            })
            .collect()
    }

    pub fn with_names(&self, text: &str) -> String {
        mention::render_plaintext(text, |who| self.saved.names.iter().find(|(id, _)| who.matches(**id)).map(|(_, name)| name.clone()))
    }

    // What we do.

    /// Signs something new and puts it in our copy. The node gets it by `owed`.
    pub fn act(&mut self, act: Act, nick: &str) -> Result<MessageId, String> {
        let (kind, version, bytes) = act.encode();
        let content = if self.private() && !matches!(act, Act::Join) {
            let (v, secret) = self.secret().ok_or("The room's secret has not arrived yet.")?;
            let (sealed, nonce) = encrypt_with_symmetric_key(&secret, &bytes);
            RoomMessageBody::private(kind, version, sealed, nonce, v)
        } else {
            RoomMessageBody::public_raw(kind, version, bytes)
        };
        // The contract would drop it without a word.
        let (size, most) = (content.content_len(), self.saved.state.configuration.configuration.max_message_size);
        if size > most {
            return Err(format!("This is too long. The room allows {most} bytes, and this takes {size}."));
        }
        let time = self.next_time();
        let message = MessageV1 { room_owner: self.saved.owner.into(), author: self.me(), time, content };
        let message = AuthorizedMessageV1::new(message, &self.saved.key);
        let id = message.id();
        let mut delta = Delta { recent_messages: Some(vec![message]), ..Default::default() };
        self.come_back(&mut delta, nick);
        let before = self.saved.state.clone();
        self.apply(delta)?;
        if !self.held().contains(&id) {
            self.saved.state = before;
            self.refresh();
            return Err("The room doesn't take messages from you.".into());
        }
        self.saved.pending.push(Pending { id: id.clone(), time, act, handed: false });
        Ok(id)
    }

    /// Not before the newest message: an answer could show above what it answers, or a full room drop it as too old.
    fn next_time(&self) -> SignedTime {
        let (now, newest) = (SignedTime::now(), self.saved.state.recent_messages.messages.last().map(|m| m.message.time));
        let after = newest.filter(|t| *t >= now).and_then(|t| t.whole_millis().checked_add(Duration::from_millis(1)));
        after.unwrap_or(now)
    }

    /// River drops members who have no message left in the room. They come back with their next one.
    fn come_back(&self, delta: &mut Delta, nick: &str) {
        let here: HashSet<MemberId> = self.members().into_iter().collect();
        if !here.contains(&self.me()) {
            delta.members = Some(MembersDelta::new(self.saved.chain.iter().filter(|m| !here.contains(&m.member.id())).cloned().collect()));
            delta.member_info = Some(vec![self.record(nick)]);
        }
    }

    /// An invitation for whoever gets hold of it, as River's app makes them.
    pub fn invitation(&self) -> Result<String, String> {
        let theirs = SigningKey::from_bytes(&rand::random());
        let member = Member { owner_member_id: self.saved.owner.into(), invited_by: self.me(), member_vk: theirs.verifying_key() };
        let mut room_secrets: Vec<_> = self.secrets.iter().map(|(v, s)| (*v, *s)).collect();
        room_secrets.sort();
        let invitee = AuthorizedMember::new(member, &self.saved.key);
        let invitation = Invitation { room: self.saved.owner, invitee_signing_key: theirs, invitee, room_secrets };
        Ok(format!("{RIVER}{}", invitation.to_encoded_string()?))
    }

    /// Whether we are among the members, so that somebody we invite can prove it.
    pub fn present(&self) -> bool {
        self.members().contains(&self.me())
    }

    /// Keeps our name right, and in a room of ours hands its secret to its members, with a new one when they changed, as
    /// River's own app does.
    pub fn chores(&mut self, nick: &str) -> Result<(), String> {
        if self.standing == Standing::Removed || !self.present() {
            return Ok(());
        }
        let held = self.saved.state.member_info.canonical(self.me()).map(|i| &i.member_info);
        let right = held.is_some_and(|i| {
            i.kem_public_key == published_kem_public_key(&self.saved.key)
                && (self.secret_or_public().is_none() || self.unseal(&i.preferred_nickname).as_deref() == Some(self.fit(nick)))
        });
        if !right {
            self.apply(Delta { member_info: Some(vec![self.record(nick)]), ..Default::default() })?;
        }
        if !self.mine() || !self.private() {
            return Ok(());
        }
        let state = &self.saved.state;
        let members: BTreeSet<MemberId> = state.members.members.iter().map(|m| m.member.id()).collect();
        let version = state.secrets.current_version.checked_add(1).filter(|_| members != self.saved.sealed_for);
        let secret = version.map(|v| (v, derive_room_secret(&self.saved.key.to_bytes(), &self.saved.owner, v)));
        let sealed = owner_distribution(&self.saved.key, state, secret.as_ref().map(|(v, s)| (*v, s)), &BTreeSet::new());
        if sealed.owner_key_pending || (version.is_none() && sealed.is_empty()) {
            return Ok(());
        }
        let record =
            |version| SecretVersionRecordV1 { version, cipher_spec: RoomCipherSpec::Aes256Gcm, created_at: SignedTime::UNIX_EPOCH };
        self.apply(Delta {
            secrets: Some(SecretsDelta {
                current_version: version,
                new_versions: version.map(|v| AuthorizedSecretVersionRecord::new(record(v), &self.saved.key)).into_iter().collect(),
                new_encrypted_secrets: vec![],
                new_member_key_wraps: sealed.wraps,
                new_encrypted_secrets_v2: sealed.blobs,
            }),
            ..Default::default()
        })?;
        self.saved.sealed_for = self.saved.state.members.members.iter().map(|m| m.member.id()).collect();
        Ok(())
    }

    // The node's side.

    /// Merges the state a node holds. `settled`: it was read after the node had answered to all that was `owed`, so what
    /// it lacks of ours it has dropped.
    pub fn arrive(&mut self, theirs: &State, nick: &str, settled: bool) -> Result<Arrived, String> {
        let there: HashSet<MessageId> = theirs.recent_messages.messages.iter().map(|m| m.id()).collect();
        let newest = theirs.recent_messages.messages.last().map(|m| m.message.time);
        let mut out = Arrived::default();
        let (confirmed, mut waiting): (Vec<_>, Vec<_>) = self.saved.pending.drain(..).partition(|p| there.contains(&p.id));
        out.confirmed = confirmed.into_iter().map(|p| p.id).collect();
        let mut refused = vec![];
        if settled {
            (refused, waiting) = waiting.into_iter().partition(|p| p.handed);
        }
        // Written while we didn't know of newer messages, and nobody else can have it yet: say it now instead, or others
        // would find it above what they have read.
        let mut overtaken = vec![];
        if waiting.iter().any(|p| !p.handed && newest.is_some_and(|t| t > p.time)) {
            (waiting, overtaken) = waiting.into_iter().partition(|p| p.handed);
        }
        let gone: HashSet<&MessageId> = refused.iter().chain(&overtaken).map(|p| &p.id).collect();
        self.saved.state.recent_messages.messages.retain(|m| !gone.contains(&m.id()));
        let params = self.params();
        let merged = self.saved.state.merge_from(&params, theirs);
        self.saved.pending = waiting;
        self.refresh();

        out.lost.extend(refused.into_iter().map(|p| (p.id, Sent::Failed { retry: true })));
        let mut renamed: HashMap<MessageId, MessageId> = HashMap::new();
        for mut p in overtaken {
            if let Some(target) = p.act.target()
                && let Some(new) = renamed.get(target)
            {
                *target = new.clone();
            }
            match self.act(p.act, nick) {
                Ok(new) => drop(renamed.insert(p.id, new)),
                Err(_) => out.lost.push((p.id, Sent::Failed { retry: true })),
            }
        }
        out.renamed = renamed.into_iter().collect();
        // Banned meanwhile, or given to the node long ago and pushed out by newer ones, which can't be told apart from
        // never having arrived.
        let here = self.held();
        self.saved.pending.retain(|p| {
            let held = here.contains(&p.id);
            if !held {
                out.lost.push((p.id.clone(), if p.handed { Sent::HandedOff } else { Sent::Failed { retry: true } }));
            }
            held
        });
        merged.map(|()| out)
    }

    /// Everything our copy has that the node's lacks. From here on, our messages may be out.
    pub fn owed(&mut self, theirs: &State) -> Option<Vec<u8>> {
        let params = self.params();
        let delta = self.saved.state.delta(&self.saved.state, &params, &theirs.summarize(theirs, &params))?;
        self.saved.pending.iter_mut().for_each(|p| p.handed = true);
        Some(cbor(&delta))
    }

    /// Our whole copy, for a node that has nothing.
    pub fn whole(&mut self) -> Result<Vec<u8>, String> {
        self.saved.pending.iter_mut().for_each(|p| p.handed = true);
        Ok(cbor(&self.saved.state.normalized(&self.params())?))
    }

    /// Merges what the room's address under an earlier room contract holds.
    pub fn carry(&mut self, mut old: State) -> Result<(), String> {
        // It points to where the old room moved, which is here.
        old.upgrade = OptionalUpgradeV1(None);
        let params = self.params();
        let old = old.normalized(&params)?;
        self.saved.state.upgrade = OptionalUpgradeV1(None);
        let merged = self.saved.state.merge_from(&params, &old);
        self.refresh();
        merged
    }

    pub fn moved_to(&mut self, generation: Generation) {
        self.saved.generation = generation;
    }

    // The rest.

    pub fn parameters(&self) -> Vec<u8> {
        cbor(&self.params())
    }

    fn params(&self) -> ChatRoomParametersV1 {
        ChatRoomParametersV1 { owner: self.saved.owner }
    }

    fn apply(&mut self, delta: Delta) -> Result<(), String> {
        let before = self.saved.state.clone();
        let applied = self.saved.state.apply_delta(&before, &self.params(), &Some(delta));
        if applied.is_err() {
            self.saved.state = before;
        }
        self.refresh();
        applied
    }

    /// Works out again what follows from the state.
    fn refresh(&mut self) {
        let s = &mut self.saved;
        self.secrets = held_secrets(&s.key, &s.owner, &s.state.secrets, &s.invited_with);
        // Only whoever can decrypt them can apply the edits, deletions and reactions of a private room.
        let actions = s.state.recent_messages.messages.iter().filter(|m| m.message.content.is_action());
        let plain = actions.filter_map(|m| Some((m.id(), decrypt(&m.message.content, &self.secrets)?))).collect();
        s.state.recent_messages.rebuild_actions_state_with_decrypted(&plain);
        for i in s.state.member_info.member_info.iter().map(|i| i.member_info.member_id).collect::<BTreeSet<_>>() {
            let sealed = s.state.member_info.canonical(i).map(|c| &c.member_info.preferred_nickname);
            if let Some(name) = sealed.and_then(|n| unseal(n, &self.secrets)) {
                s.names.insert(i, name);
            }
        }
        self.standing = self.work_out_standing();
    }

    fn work_out_standing(&self) -> Standing {
        if !self.present() {
            // Whether it would have us back depends on bans of us and of whoever invited us, and on its size: try.
            let content = RoomMessageBody::join_event();
            let time = self.next_time();
            let message = MessageV1 { room_owner: self.saved.owner.into(), author: self.me(), time, content };
            let mut delta = Delta { recent_messages: Some(vec![AuthorizedMessageV1::new(message, &self.saved.key)]), ..Default::default() };
            self.come_back(&mut delta, PLACEHOLDER_NICKNAME);
            let mut state = self.saved.state.clone();
            let applied = state.apply_delta(&self.saved.state, &self.params(), &Some(delta));
            if applied.is_err() || !state.members.members.iter().any(|m| m.member.id() == self.me()) {
                let s = &self.saved.state;
                let banned = s.members.banned_member_ids(&s.ban_evidence, &s.bans, &s.member_info, &self.params());
                let ours = self.saved.chain.iter().any(|m| banned.contains(&m.member.id()));
                return if ours { Standing::Removed } else { Standing::Full };
            }
        }
        if self.secret_or_public().is_some() { Standing::Writes } else { Standing::Locked }
    }

    /// The secret new messages are sealed with.
    fn secret(&self) -> Option<(u32, [u8; 32])> {
        let version = self.saved.state.secrets.current_version;
        self.secrets.get(&version).map(|s| (version, *s))
    }

    /// `None` in a private room whose secret we lack.
    fn secret_or_public(&self) -> Option<Option<(u32, [u8; 32])>> {
        if self.private() { self.secret().map(Some) } else { Some(None) }
    }

    fn fit<'a>(&self, nick: &'a str) -> &'a str {
        let most = self.saved.state.configuration.configuration.max_nickname_size;
        if nick.len() <= most { nick } else { PLACEHOLDER_NICKNAME }
    }

    /// Our entry in the list of names, which also has the key that the room's secret is sealed to for us.
    fn record(&self, nick: &str) -> AuthorizedMemberInfo {
        let held = self.saved.state.member_info.canonical(self.me()).map(|i| &i.member_info);
        let name = match self.secret_or_public() {
            Some(Some((v, secret))) => seal_bytes(self.fit(nick).as_bytes(), &secret, v),
            Some(None) => SealedBytes::public(self.fit(nick).into()),
            // People banned since can read what an older secret seals. River's apps say this until they have the new one.
            None => match (held, self.secrets.iter().max_by_key(|(v, _)| **v)) {
                (Some(held), _) => held.preferred_nickname.clone(),
                (None, Some((v, secret))) => seal_bytes(PLACEHOLDER_NICKNAME.as_bytes(), secret, *v),
                (None, None) => SealedBytes::public(PLACEHOLDER_NICKNAME.into()),
            },
        };
        let info = MemberInfo {
            member_id: self.me(),
            version: held.map_or(0, |i| i.version.saturating_add(1)),
            preferred_nickname: name,
            deputies: held.map(|i| i.deputies.clone()).unwrap_or_default(),
            kem_public_key: published_kem_public_key(&self.saved.key),
        };
        AuthorizedMemberInfo::new_with_member_key(info, &self.saved.key)
    }

    fn unseal(&self, sealed: &SealedBytes) -> Option<String> {
        unseal(sealed, &self.secrets)
    }

    fn open(&self, content: &RoomMessageBody) -> Option<DecodedContent> {
        RoomMessageBody::public_raw(content.content_type(), content.content_version(), decrypt(content, &self.secrets)?).decode_content()
    }
}

fn unseal(sealed: &SealedBytes, secrets: &Secrets) -> Option<String> {
    let bytes = unseal_bytes_with_secrets(sealed, secrets).ok()?;
    Some(String::from_utf8_lossy(&bytes).trim().to_owned()).filter(|s| !s.is_empty())
}

fn decrypt(content: &RoomMessageBody, secrets: &Secrets) -> Option<Vec<u8>> {
    match content {
        RoomMessageBody::Public { data, .. } => Some(data.clone()),
        RoomMessageBody::Private { ciphertext, nonce, secret_version, .. } => {
            decrypt_with_symmetric_key(secrets.get(secret_version)?, ciphertext, nonce).ok()
        }
    }
}
