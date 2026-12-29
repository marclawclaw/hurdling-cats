//! The rooms and every message seen in them, in an SQLCipher file. River itself keeps only a room's newest hundred.

use crate::{
    interface::{
        Body, Sent,
        contract::{Code, Error, Result},
    },
    room::{Act, Arrived, Room, View},
    secrets::Key,
};
use river_core::{
    SignedTime,
    room_state::{member::MemberId, message::MessageId},
};
use rusqlite::{Connection, OptionalExtension as _, Row as SqlRow, params, types::Type};
use serde::{Serialize, de::DeserializeOwned};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::{Mutex, MutexGuard},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

pub struct Store(Mutex<Connection>);

/// One message of the archive.
#[derive(Clone, Debug)]
pub struct Row {
    pub id: i64,
    /// Nanoseconds. With `river` it gives River's own order.
    pub at: i64,
    pub river: MessageId,
    pub author: MemberId,
    pub mine: bool,
    pub body: Body,
    pub edited: bool,
    pub reply: Option<MessageId>,
    pub reactions: Reactions,
    pub sent: Option<Sent>,
}

type Reactions = BTreeMap<String, BTreeSet<MemberId>>;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub unread: u32,
    pub mentions: u32,
    /// When we came to the room, in milliseconds.
    pub since: u64,
    /// River had already dropped messages by then.
    pub cut: bool,
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS facts (name TEXT PRIMARY KEY, value TEXT NOT NULL) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS rooms (room TEXT PRIMARY KEY, saved BLOB NOT NULL, since INTEGER NOT NULL, cut INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS messages (
  id INTEGER PRIMARY KEY AUTOINCREMENT, room TEXT NOT NULL, at INTEGER NOT NULL, river INTEGER NOT NULL,
  author INTEGER NOT NULL, mine INTEGER NOT NULL, body TEXT NOT NULL, edited INTEGER NOT NULL, reply INTEGER,
  reactions TEXT NOT NULL, sent TEXT NOT NULL, unread INTEGER NOT NULL, mention INTEGER NOT NULL, request TEXT,
  UNIQUE (room, river), UNIQUE (room, request));
CREATE INDEX IF NOT EXISTS by_time ON messages (room, at, river);
";

const COLUMNS: &str = "id, at, river, author, mine, body, edited, reply, reactions, sent";

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

fn failed(e: rusqlite::Error) -> Error {
    Error::new(Code::Failed, format!("The chat history can't be used: {e}"))
}

fn nanos(t: SignedTime) -> i64 {
    i64::try_from(t.since_epoch().as_nanos()).unwrap_or(i64::MAX)
}

fn json(value: &impl Serialize) -> String {
    serde_json::to_string(value).expect("these types have string keys only")
}

fn from_json<T: DeserializeOwned>(row: &SqlRow, column: usize) -> rusqlite::Result<T> {
    serde_json::from_str(&row.get::<_, String>(column)?)
        .map_err(|e| rusqlite::Error::FromSqlConversionFailure(column, Type::Text, e.into()))
}

fn message(id: i64) -> MessageId {
    MessageId(freenet_scaffold::util::FastHash(id))
}

fn member(id: i64) -> MemberId {
    MemberId(freenet_scaffold::util::FastHash(id))
}

fn row(r: &SqlRow) -> rusqlite::Result<Row> {
    Ok(Row {
        id: r.get(0)?,
        at: r.get(1)?,
        river: message(r.get(2)?),
        author: member(r.get(3)?),
        mine: r.get(4)?,
        body: from_json(r, 5)?,
        edited: r.get(6)?,
        reply: r.get::<_, Option<i64>>(7)?.map(message),
        reactions: from_json(r, 8)?,
        sent: from_json(r, 9)?,
    })
}

impl Store {
    pub fn open(path: &Path, key: &Key) -> Result<Self> {
        let db = Connection::open(path).map_err(failed)?;
        db.busy_timeout(Duration::from_secs(5)).map_err(failed)?;
        db.pragma_update(None, "key", format!("x'{}'", hex::encode(key))).map_err(failed)?;
        db.pragma_update(None, "journal_mode", "wal").map_err(failed)?;
        db.pragma_update(None, "secure_delete", true).map_err(failed)?;
        db.execute_batch(SCHEMA).map_err(failed)?;
        Ok(Self(Mutex::new(db)))
    }

    fn db(&self) -> MutexGuard<'_, Connection> {
        self.0.lock().unwrap()
    }

    pub fn fact(&self, name: &str) -> Result<Option<String>> {
        self.db().query_row("SELECT value FROM facts WHERE name = ?", [name], |r| r.get(0)).optional().map_err(failed)
    }

    pub fn set_fact(&self, name: &str, value: &str) -> Result<()> {
        self.db().execute("INSERT OR REPLACE INTO facts VALUES (?, ?)", [name, value]).map(drop).map_err(failed)
    }

    pub fn rooms(&self) -> Result<Vec<(String, Vec<u8>)>> {
        self.db()
            .prepare("SELECT room, saved FROM rooms")
            .map_err(failed)?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(failed)?
            .collect::<rusqlite::Result<_>>()
            .map_err(failed)
    }

    pub fn forget(&self, id: &str) -> Result<()> {
        let mut db = self.db();
        let tx = db.transaction().map_err(failed)?;
        for table in ["messages", "rooms"] {
            tx.execute(&format!("DELETE FROM {table} WHERE room = ?"), [id]).map_err(failed)?;
        }
        tx.commit().map_err(failed)
    }

    /// Writes a room down as it is now, and what became of its messages. Answers whether anything is different.
    pub fn keep(&self, id: &str, room: &Room, arrived: &Arrived) -> Result<bool> {
        let mut db = self.db();
        let tx = db.transaction().map_err(failed)?;
        let changed = keep(&tx, id, room, arrived).map_err(failed)?;
        tx.commit().map_err(failed)?;
        Ok(changed)
    }

    /// The newest `limit` rows, or those before the row `before`, oldest first.
    pub fn rows(&self, room: &str, before: Option<&Row>, limit: u32) -> Result<Vec<Row>> {
        let (at, river) = before.map_or((i64::MAX, i64::MAX), |b| (b.at, b.river.0.0));
        let sql = format!("SELECT {COLUMNS} FROM messages WHERE room = ? AND (at, river) < (?, ?) ORDER BY at DESC, river DESC LIMIT ?");
        let mut rows = self
            .db()
            .prepare_cached(&sql)
            .map_err(failed)?
            .query_map(params![room, at, river, limit], row)
            .map_err(failed)?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(failed)?;
        rows.reverse();
        Ok(rows)
    }

    pub fn row(&self, room: &str, id: i64) -> Result<Option<Row>> {
        let sql = format!("SELECT {COLUMNS} FROM messages WHERE room = ? AND id = ?");
        self.db().prepare_cached(&sql).and_then(|mut q| q.query_row(params![room, id], row).optional()).map_err(failed)
    }

    pub fn find(&self, room: &str, river: &MessageId) -> Result<Option<Row>> {
        find(&self.db(), room, river).map_err(failed)
    }

    /// The message that a request made, so that asking again finds the same one.
    pub fn answered(&self, room: &str, request: &str) -> Result<Option<i64>> {
        self.db()
            .query_row("SELECT id FROM messages WHERE room = ? AND request = ?", [room, request], |r| r.get(0))
            .optional()
            .map_err(failed)
    }

    pub fn summary(&self, room: &str) -> Result<Summary> {
        self.db()
            .prepare_cached(
                "SELECT (SELECT count(*) FROM messages m WHERE m.room = r.room AND unread),
                (SELECT count(*) FROM messages m WHERE m.room = r.room AND unread AND mention), since, cut FROM rooms r WHERE room = ?",
            )
            .and_then(|mut q| {
                q.query_row([room], |r| {
                    Ok(Summary { unread: r.get(0)?, mentions: r.get(1)?, since: r.get::<_, i64>(2)? as u64, cut: r.get(3)? })
                })
            })
            .map_err(failed)
    }

    /// The newest message before the first one that was not read.
    pub fn read_to(&self, room: &str) -> Result<Option<i64>> {
        self.db()
            .prepare_cached(
                "SELECT m.id FROM messages m WHERE m.room = ?1 AND NOT EXISTS
                (SELECT 1 FROM messages u WHERE u.room = ?1 AND u.unread AND (u.at, u.river) <= (m.at, m.river))
                ORDER BY m.at DESC, m.river DESC LIMIT 1",
            )
            .and_then(|mut q| q.query_row([room], |r| r.get(0)).optional())
            .map_err(failed)
    }

    pub fn read_up_to(&self, room: &str, last: &Row) -> Result<bool> {
        self.db()
            .execute(
                "UPDATE messages SET unread = 0 WHERE room = ? AND unread AND (at, river) <= (?, ?)",
                params![room, last.at, last.river.0.0],
            )
            .map(|n| n > 0)
            .map_err(failed)
    }
}

fn find(db: &Connection, room: &str, river: &MessageId) -> rusqlite::Result<Option<Row>> {
    let sql = format!("SELECT {COLUMNS} FROM messages WHERE room = ? AND river = ?");
    db.prepare_cached(&sql)?.query_row(params![room, river.0.0], row).optional()
}

fn keep(db: &Connection, id: &str, room: &Room, arrived: &Arrived) -> rusqlite::Result<bool> {
    let saved = room.save();
    let was: Option<Vec<u8>> = db.query_row("SELECT saved FROM rooms WHERE room = ?", [id], |r| r.get(0)).optional()?;
    if was.as_ref() == Some(&saved) && arrived.lost.is_empty() && arrived.renamed.is_empty() {
        return Ok(false);
    }
    // What was said before we came is not news.
    let first = was.is_none();
    db.execute(
        "INSERT INTO rooms VALUES (?1, ?2, ?3, ?4) ON CONFLICT (room) DO UPDATE SET saved = ?2",
        params![id, saved, now_ms() as i64, room.full()],
    )?;
    for (old, new) in &arrived.renamed {
        db.execute("UPDATE messages SET river = ? WHERE room = ? AND river = ?", params![new.0.0, id, old.0.0])?;
    }
    for view in room.views() {
        show(db, id, room, &view, first)?;
    }
    if let Some((river, request)) = &arrived.asked {
        db.execute("UPDATE messages SET request = ? WHERE room = ? AND river = ?", params![request, id, river.0.0])?;
    }
    for late in room.late() {
        change(db, id, late.by, &late.act, room)?;
    }
    for (lost, sent) in &arrived.lost {
        db.execute("UPDATE messages SET sent = ? WHERE room = ? AND river = ?", params![json(&Some(sent)), id, lost.0.0])?;
        // Coming back to a room is not something to try again by hand.
        if find(db, id, lost)?.is_some_and(|r| matches!(r.body, Body::Notice(_))) {
            db.execute("DELETE FROM messages WHERE room = ? AND river = ?", params![id, lost.0.0])?;
        }
    }
    Ok(true)
}

fn show(db: &Connection, id: &str, room: &Room, view: &View, first: bool) -> rusqlite::Result<()> {
    let mine = view.author == room.me();
    let sent = mine.then(|| if room.is_pending(&view.id) { Sent::Queued } else { Sent::Accepted });
    let news = !first && !mine && !matches!(view.body, Body::Notice(_) | Body::Deleted);
    let to_me = match &view.reply {
        Some(target) if news => find(db, id, target)?.is_some_and(|t| t.mine),
        _ => false,
    };
    // A deleted message has nothing more to say, and one that others deleted before it was read is no news.
    db.prepare_cached(
        "INSERT INTO messages (room, at, river, author, mine, body, edited, reply, reactions, sent, unread, mention)
        VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
        ON CONFLICT (room, river) DO UPDATE SET at = ?2, body = ?6, edited = ?7, reply = ?8, reactions = ?9,
        sent = CASE WHEN mine AND ?5 THEN ?10 ELSE sent END, unread = unread AND NOT ?13",
    )?
    .execute(params![
        id,
        nanos(view.time),
        view.id.0.0,
        view.author.0.0,
        mine,
        json(&view.body),
        view.edited,
        view.reply.as_ref().map(|r| r.0.0),
        json(&view.reactions),
        json(&sent),
        news,
        news && (view.mentions_me || to_me),
        view.body == Body::Deleted,
    ])
    .map(drop)
}

/// Does to a message of the archive what River would do to one it still has.
fn change(db: &Connection, id: &str, by: MemberId, act: &Act, room: &Room) -> rusqlite::Result<()> {
    let (Act::Edit { target, .. } | Act::Delete { target } | Act::React { target, .. }) = act else { return Ok(()) };
    let Some(mut row) = find(db, id, target)?.filter(|r| r.body != Body::Deleted) else { return Ok(()) };
    match act {
        Act::Edit { text, .. } if by == row.author && matches!(row.body, Body::Text { .. }) => {
            (row.body, row.edited) = (Body::text(room.with_names(text)), true);
        }
        Act::Delete { .. } if by == row.author => {
            (row.body, row.reply, row.reactions) = (Body::Deleted, None, Reactions::new());
        }
        Act::React { emoji, on, .. } => {
            let who = row.reactions.entry(emoji.clone()).or_default();
            if *on {
                who.insert(by)
            } else {
                who.remove(&by)
            };
            row.reactions.retain(|_, who| !who.is_empty());
        }
        _ => return Ok(()),
    }
    db.execute(
        "UPDATE messages SET body = ?, edited = ?, reply = ?, reactions = ?, unread = unread AND NOT ? WHERE id = ?",
        params![json(&row.body), row.edited, row.reply.map(|r| r.0.0), json(&row.reactions), row.body == Body::Deleted, row.id],
    )
    .map(drop)
}
