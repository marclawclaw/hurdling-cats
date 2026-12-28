//! The parts of Discord's objects that are used. Everything that can be missing may be, so that one odd
//! message doesn't hide the others.

use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};
use twilight_model::{channel::permission_overwrite::PermissionOverwrite, guild::Permissions};

/// Discord's epoch, 2015.
const EPOCH_MS: u64 = 1_420_070_400_000;

/// A snowflake. It holds the time it was made, so ids sort by age.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Id(pub u64);

impl Id {
    pub fn parse(text: &str) -> Option<Id> {
        text.parse().ok().filter(|n| *n > 0).map(Id)
    }

    pub fn ms(self) -> u64 {
        (self.0 >> 22) + EPOCH_MS
    }

    /// The first id of that time.
    pub fn at(ms: u64) -> Id {
        Id(ms.saturating_sub(EPOCH_MS) << 22)
    }
}

impl std::fmt::Display for Id {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl Serialize for Id {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Id {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = std::borrow::Cow::<str>::deserialize(d)?;
        text.parse().map(Id).map_err(D::Error::custom)
    }
}

/// Reads `null` as the default, which Discord sends for some empty things.
fn or_default<'de, D: Deserializer<'de>, T: Default + Deserialize<'de>>(d: D) -> Result<T, D::Error> {
    Ok(Option::deserialize(d)?.unwrap_or_default())
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct User {
    pub id: Id,
    pub username: String,
    #[serde(default)]
    pub global_name: Option<String>,
    /// "0" except on bots, and on webhooks "0000".
    #[serde(default)]
    pub discriminator: Option<String>,
    #[serde(default)]
    pub bot: bool,
    /// Only on users that a message mentions.
    #[serde(default, skip_serializing)]
    pub member: Option<Member>,
}

impl User {
    /// The name nobody else has.
    pub fn handle(&self) -> String {
        match self.discriminator.as_deref() {
            None | Some("" | "0" | "0000") => self.username.clone(),
            Some(d) => format!("{}#{d}", self.username),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct Member {
    #[serde(default)]
    pub user: Option<Box<User>>,
    #[serde(default)]
    pub nick: Option<String>,
    #[serde(default)]
    pub roles: Vec<Id>,
    /// When a timeout ends. May have passed.
    #[serde(default)]
    pub communication_disabled_until: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Role {
    pub id: Id,
    pub name: String,
    pub permissions: Permissions,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Guild {
    pub id: Id,
    pub name: String,
    pub owner_id: Id,
    #[serde(default)]
    pub roles: Vec<Role>,
    #[serde(default)]
    pub joined_at: Option<String>,
    #[serde(default)]
    pub channels: Vec<Channel>,
    #[serde(default)]
    pub threads: Vec<Channel>,
    #[serde(default)]
    pub members: Vec<Member>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Channel {
    pub id: Id,
    #[serde(rename = "type")]
    pub kind: u8,
    #[serde(default)]
    pub guild_id: Option<Id>,
    #[serde(default)]
    pub parent_id: Option<Id>,
    #[serde(default)]
    pub position: i64,
    #[serde(default, deserialize_with = "or_default")]
    pub name: String,
    #[serde(default, deserialize_with = "or_default")]
    pub permission_overwrites: Vec<PermissionOverwrite>,
    #[serde(default)]
    pub last_message_id: Option<Id>,
    #[serde(default)]
    pub message_count: u32,
    #[serde(default)]
    pub thread_metadata: ThreadMetadata,
    #[serde(default)]
    pub recipients: Vec<User>,
    #[serde(default, deserialize_with = "or_default")]
    pub flags: u64,
    /// The post's first message, in the answer to making it.
    #[serde(default)]
    pub message: Option<Box<Message>>,
}

impl Channel {
    /// A direct chat, or a group of people. Bots are never in the second.
    pub fn is_dm(&self) -> bool {
        matches!(self.kind, 1 | 3)
    }

    pub fn is_group(&self) -> bool {
        self.kind == 3
    }

    /// Text and announcement channels.
    pub fn is_text(&self) -> bool {
        matches!(self.kind, 0 | 5)
    }

    /// Forum and media channels, which hold only threads.
    pub fn is_forum(&self) -> bool {
        matches!(self.kind, 15 | 16)
    }

    pub fn is_category(&self) -> bool {
        self.kind == 4
    }

    pub fn is_thread(&self) -> bool {
        matches!(self.kind, 10..=12)
    }

    /// The account can't see it, and what Discord tells of it isn't true.
    pub fn is_obscured(&self) -> bool {
        self.flags & (1 << 17) != 0
    }

    pub fn needs_tag(&self) -> bool {
        self.flags & (1 << 4) != 0
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct ThreadMetadata {
    #[serde(default)]
    pub archived: bool,
    #[serde(default)]
    pub locked: bool,
    #[serde(default)]
    pub archive_timestamp: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Message {
    pub id: Id,
    pub channel_id: Id,
    #[serde(default)]
    pub guild_id: Option<Id>,
    pub author: User,
    #[serde(default)]
    pub member: Option<Member>,
    #[serde(default, rename = "type")]
    pub kind: u8,
    #[serde(default)]
    pub content: String,
    #[serde(default)]
    pub edited_timestamp: Option<String>,
    #[serde(default)]
    pub attachments: Vec<Attachment>,
    #[serde(default)]
    pub embeds: Vec<Embed>,
    #[serde(default)]
    pub sticker_items: Vec<Named>,
    #[serde(default)]
    pub components: Vec<serde::de::IgnoredAny>,
    /// `None` when Discord didn't say, as when it tells of an edit.
    #[serde(default)]
    pub reactions: Option<Vec<Reaction>>,
    #[serde(default)]
    pub message_reference: Option<Reference>,
    #[serde(default)]
    pub referenced_message: Option<Box<Message>>,
    #[serde(default)]
    pub message_snapshots: Vec<Snapshot>,
    #[serde(default)]
    pub mentions: Vec<User>,
    #[serde(default)]
    pub mention_roles: Vec<Id>,
    #[serde(default)]
    pub mention_everyone: bool,
    #[serde(default)]
    pub poll: Option<Poll>,
    #[serde(default)]
    pub thread: Option<Box<Channel>>,
    #[serde(default)]
    pub webhook_id: Option<Id>,
    #[serde(default)]
    pub nonce: serde_json::Value,
    /// Ours: what it said is gone, and the row stays.
    #[serde(skip)]
    pub deleted: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Reference {
    #[serde(default)]
    pub message_id: Option<Id>,
    #[serde(default)]
    pub channel_id: Option<Id>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Snapshot {
    pub message: Forwarded,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Forwarded {
    #[serde(default)]
    pub content: String,
    #[serde(default)]
    pub attachments: Vec<Attachment>,
    #[serde(default)]
    pub embeds: Vec<Embed>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Attachment {
    pub id: Id,
    pub filename: String,
    #[serde(default)]
    pub content_type: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Embed {
    #[serde(default, rename = "type")]
    pub kind: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub fields: Vec<Field>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Field {
    pub name: String,
    pub value: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Named {
    pub name: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Poll {
    pub question: Question,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Question {
    #[serde(default)]
    pub text: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Reaction {
    pub emoji: Emoji,
    pub count: u32,
    #[serde(default)]
    pub me: bool,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Emoji {
    /// `None` on Unicode ones.
    #[serde(default)]
    pub id: Option<Id>,
    #[serde(default)]
    pub name: Option<String>,
}

impl Emoji {
    /// As shown: the emoji itself, or the name of a server's own.
    pub fn shown(&self) -> String {
        let name = self.name.as_deref().unwrap_or("deleted emoji");
        if self.id.is_some() { format!(":{name}:") } else { name.into() }
    }

    /// Whether two are the same. Some clients leave out the mark that asks for a coloured picture.
    pub fn is(&self, other: &Emoji) -> bool {
        let bare = |e: &Emoji| e.name.as_deref().unwrap_or_default().replace('\u{fe0f}', "");
        if self.id.is_some() || other.id.is_some() { self.id == other.id } else { bare(self) == bare(other) }
    }
}

/// What someone's account has read of a channel, as Discord keeps it.
#[derive(Clone, Copy, Debug, Default, Deserialize)]
pub struct ReadState {
    pub id: Id,
    /// 0 for channels.
    #[serde(default)]
    pub read_state_type: u8,
    #[serde(default, deserialize_with = "or_default")]
    pub last_message_id: Id,
    #[serde(default, deserialize_with = "or_default")]
    pub mention_count: u32,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Relationship {
    pub id: Id,
    /// 1 for friends.
    #[serde(rename = "type")]
    pub kind: u8,
    #[serde(default)]
    pub user: Option<User>,
}
