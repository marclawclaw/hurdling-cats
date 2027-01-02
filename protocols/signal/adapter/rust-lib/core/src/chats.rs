//! The chats' history, in an SQLCipher file of its own beside presage's store and under the same key: presage
//! keeps messages as they came, without what was read, sent or is still to be sent, and would write to a shared
//! file from another connection while a call waits here.

use crate::{
    history::{History, Old, Past},
    interface::{
        Body, Sent,
        contract::{Code, Error, Result},
    },
    secrets::Key,
    translate::{Event, Name, New, Part, Picture, Quoted, Timer},
};
use presage::{libsignal_service::prelude::ProtobufMessage as _, proto::AttachmentPointer};
use rusqlite::{Connection, OptionalExtension as _, Row as SqlRow, params, types::Type};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    path::Path,
    sync::{Mutex, MutexGuard},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

pub struct Chats(Mutex<Connection>);

/// One row of a chat.
#[derive(Clone, Debug)]
pub struct Row {
    pub id: i64,
    pub at: u64,
    pub name: Name,
    /// 0 for the message, and more for its further attachments.
    pub part: u32,
    pub mine: bool,
    pub body: Body,
    pub quote: Option<Quoted>,
    /// How often it was edited.
    pub revisions: u32,
    /// The timestamp of its newest revision.
    pub latest: u64,
    /// Who reacted, and with what. One each.
    pub reactions: Vec<(String, String)>,
    pub sent: Option<Sent>,
    pub unread: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub unread: u32,
    pub mentions: u32,
    /// Whether some were unread on the phone when this device was linked. They are no news: the phone told of them.
    pub unread_there: bool,
}

/// Something Signal has still to be told. Kept until it was, and through restarts.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Job {
    Message {
        ts: u64,
    },
    /// `was` is what it goes back to if Signal refuses.
    Edit {
        ts: u64,
        revision: u64,
        was: String,
    },
    Delete {
        ts: u64,
        was: Body,
    },
    React {
        target: Name,
        emoji: String,
        remove: bool,
        was: Option<String>,
    },
    Read {
        messages: Vec<Name>,
    },
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS chats (chat TEXT PRIMARY KEY, master_key BLOB) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS messages (
  id INTEGER PRIMARY KEY AUTOINCREMENT, chat TEXT NOT NULL, at INTEGER NOT NULL,
  author TEXT NOT NULL, ts INTEGER NOT NULL, part INTEGER NOT NULL, mine INTEGER NOT NULL,
  body TEXT NOT NULL, quote TEXT NOT NULL, reactions TEXT NOT NULL, sent TEXT NOT NULL,
  unread INTEGER NOT NULL, mention INTEGER NOT NULL, expire INTEGER, expires INTEGER,
  UNIQUE (chat, author, ts, part));
CREATE INDEX IF NOT EXISTS by_time ON messages (chat, at, id);
CREATE INDEX IF NOT EXISTS by_expiry ON messages (expires) WHERE expires IS NOT NULL;
CREATE INDEX IF NOT EXISTS by_unread ON messages (chat, at, id) WHERE unread;
CREATE INDEX IF NOT EXISTS by_waiting ON messages (chat, at, id) WHERE expires IS NULL AND expire IS NOT NULL;
CREATE INDEX IF NOT EXISTS by_mine ON messages (chat) WHERE mine;
CREATE TABLE IF NOT EXISTS pictures (
  message INTEGER PRIMARY KEY REFERENCES messages (id) ON DELETE CASCADE, pointer BLOB NOT NULL, file BLOB);
CREATE TABLE IF NOT EXISTS revisions (
  chat TEXT NOT NULL, author TEXT NOT NULL, revision INTEGER NOT NULL, ts INTEGER NOT NULL,
  PRIMARY KEY (chat, author, revision)) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS outbox (id INTEGER PRIMARY KEY AUTOINCREMENT, chat TEXT NOT NULL, job TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS names (person TEXT PRIMARY KEY, name TEXT NOT NULL) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS timers (person TEXT PRIMARY KEY, seconds INTEGER NOT NULL, version INTEGER NOT NULL) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS left_groups (chat TEXT PRIMARY KEY) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS history (
  one INTEGER PRIMARY KEY CHECK (one = 1), state TEXT NOT NULL, key BLOB, until INTEGER NOT NULL, done INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS gone (chat TEXT, author TEXT, ts INTEGER, PRIMARY KEY (chat, author, ts)) WITHOUT ROWID;
CREATE TRIGGER IF NOT EXISTS stay_gone AFTER DELETE ON messages WHEN EXISTS (SELECT 1 FROM history WHERE key IS NOT NULL) BEGIN
  INSERT OR IGNORE INTO gone VALUES (old.chat, old.author, old.ts);
END;
";

// `unread` is 1 for news, and for what was unread on the phone when this device was linked:
const UNREAD_THERE: u32 = 2;
// `history` has one row, or none if linked by a version without it. It has the archive's key until that is read, and how
// many of its frames were. Until then `gone` has what was removed here, which the archive may still hold.

/// Stands among the timers once the phone has told all it knows.
const ALL_TOLD: &str = "";

const COLUMNS: &str = "id, at, author, ts, part, mine, body, quote, reactions, sent, unread,
  (SELECT count(*) FROM revisions r WHERE r.chat = m.chat AND r.author = m.author AND r.ts = m.ts),
  coalesce((SELECT max(revision) FROM revisions r WHERE r.chat = m.chat AND r.author = m.author AND r.ts = m.ts), ts)";

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

fn failed(e: rusqlite::Error) -> Error {
    Error::new(Code::Failed, format!("The chat history can't be used: {e}"))
}

/// Timestamps come from other people, and SQLite has no unsigned integers.
fn int(n: u64) -> i64 {
    n.min(i64::MAX as u64) as i64
}

fn json(value: &impl Serialize) -> String {
    serde_json::to_string(value).expect("these types have string keys only")
}

fn from_json<T: DeserializeOwned>(row: &SqlRow, column: usize) -> rusqlite::Result<T> {
    serde_json::from_str(&row.get::<_, String>(column)?)
        .map_err(|e| rusqlite::Error::FromSqlConversionFailure(column, Type::Text, e.into()))
}

fn row(r: &SqlRow) -> rusqlite::Result<Row> {
    Ok(Row {
        id: r.get(0)?,
        at: r.get::<_, i64>(1)? as u64,
        name: Name { author: r.get(2)?, ts: r.get::<_, i64>(3)? as u64 },
        part: r.get(4)?,
        mine: r.get(5)?,
        body: from_json(r, 6)?,
        quote: from_json(r, 7)?,
        reactions: from_json(r, 8)?,
        sent: from_json(r, 9)?,
        unread: r.get(10)?,
        revisions: r.get(11)?,
        latest: r.get::<_, i64>(12)? as u64,
    })
}

fn picture(r: &SqlRow) -> rusqlite::Result<(i64, Picture)> {
    let pointer = AttachmentPointer::decode(r.get_ref(1)?.as_blob()?)
        .map_err(|e| rusqlite::Error::FromSqlConversionFailure(1, Type::Blob, e.into()))?;
    Ok((r.get(0)?, Picture { pointer, file: r.get(2)? }))
}

impl Chats {
    pub fn open(path: &Path, key: &Key) -> Result<Self> {
        let db = Connection::open(path).map_err(failed)?;
        db.busy_timeout(Duration::from_secs(5)).map_err(failed)?;
        db.pragma_update(None, "key", format!("x'{}'", hex::encode(key))).map_err(failed)?;
        db.pragma_update(None, "journal_mode", "wal").map_err(failed)?;
        db.pragma_update(None, "secure_delete", true).map_err(failed)?;
        // A picture goes with its message.
        db.pragma_update(None, "foreign_keys", true).map_err(failed)?;
        db.execute_batch(SCHEMA).map_err(failed)?;
        Ok(Self(Mutex::new(db)))
    }

    fn db(&self) -> MutexGuard<'_, Connection> {
        self.0.lock().unwrap()
    }

    /// Shows a chat, whether or not it has messages. A group's key is needed to write to it.
    pub fn show(&self, chat: &str, master_key: Option<[u8; 32]>) -> Result<()> {
        show(&self.db(), chat, master_key).map_err(failed)
    }

    /// The chats shown, with the keys of those that are groups.
    pub fn shown(&self) -> Result<Vec<(String, Option<[u8; 32]>)>> {
        self.db()
            .prepare_cached("SELECT chat, master_key FROM chats")
            .map_err(failed)?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(failed)?
            .collect::<rusqlite::Result<_>>()
            .map_err(failed)
    }

    pub fn forget(&self, chat: &str) -> Result<()> {
        let mut db = self.db();
        let tx = db.transaction().map_err(failed)?;
        for table in ["messages", "revisions", "outbox", "chats", "left_groups"] {
            tx.execute(&format!("DELETE FROM {table} WHERE chat = ?"), [chat]).map_err(failed)?;
        }
        tx.commit().map_err(failed)
    }

    pub fn summary(&self, chat: &str) -> Result<Summary> {
        self.db()
            .prepare_cached(
                "SELECT count(*) FILTER (WHERE unread = 1), coalesce(sum(mention), 0), coalesce(max(unread) = ?, 0)
                FROM messages WHERE chat = ? AND unread AND (expires IS NULL OR expires > ?)",
            )
            .map_err(failed)?
            .query_row(params![UNREAD_THERE, chat, int(now_ms())], |r| {
                Ok(Summary { unread: r.get(0)?, mentions: r.get(1)?, unread_there: r.get(2)? })
            })
            .map_err(failed)
    }

    /// The newest `limit` rows, or those before the row `before`, oldest first.
    pub fn rows(&self, chat: &str, before: Option<&Row>, limit: u32) -> Result<Vec<Row>> {
        let (at, id) = before.map_or((i64::MAX, i64::MAX), |b| (int(b.at), b.id));
        let sql = format!(
            "SELECT {COLUMNS} FROM messages m WHERE chat = ? AND (at, id) < (?, ?) AND (expires IS NULL OR expires > ?)
            ORDER BY at DESC, id DESC LIMIT ?"
        );
        let mut rows = self
            .db()
            .prepare_cached(&sql)
            .map_err(failed)?
            .query_map(params![chat, at, id, int(now_ms()), limit], row)
            .map_err(failed)?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(failed)?;
        rows.reverse();
        Ok(rows)
    }

    /// A row by its message's first or any later timestamp.
    pub fn row(&self, chat: &str, name: &Name, part: u32) -> Result<Option<Row>> {
        find(&self.db(), chat, name, part).map_err(failed)
    }

    /// The first row that was not read yet.
    pub fn first_unread(&self, chat: &str) -> Result<Option<Row>> {
        self.db()
            .prepare_cached(&format!("SELECT {COLUMNS} FROM messages m WHERE chat = ? AND unread ORDER BY at, id LIMIT 1"))
            .map_err(failed)?
            .query_row([chat], row)
            .optional()
            .map_err(failed)
    }

    pub fn wrote_in(&self, chat: &str) -> Result<bool> {
        self.db().query_row("SELECT EXISTS (SELECT 1 FROM messages WHERE chat = ? AND mine)", [chat], |r| r.get(0)).map_err(failed)
    }

    /// Adds a message of ours and has it sent. Answers its timestamp, which no other message has.
    pub fn say(&self, chat: &str, me: &str, parts: Vec<Part>, quote: Option<Quoted>) -> Result<u64> {
        let mut db = self.db();
        let tx = db.transaction().map_err(failed)?;
        let last: i64 = tx.query_row("SELECT coalesce(max(ts), 0) FROM messages WHERE mine", [], |r| r.get(0)).map_err(failed)?;
        let revision: i64 =
            tx.query_row("SELECT coalesce(max(revision), 0) FROM revisions WHERE author = ?", [me], |r| r.get(0)).map_err(failed)?;
        let ts = now_ms().max(last.max(revision) as u64 + 1);
        let new =
            New { name: Name { author: me.into(), ts }, parts, quote, mentions_me: false, expire: None, expire_from: None, news: false };
        add(&tx, chat, me, &new, Some(Sent::Queued), ts).map_err(failed)?;
        put(&tx, chat, &Job::Message { ts }).map_err(failed)?;
        tx.commit().map_err(failed)?;
        Ok(ts)
    }

    /// The picture of a row. `None` once the row is gone.
    pub fn picture(&self, row: i64) -> Result<Option<Picture>> {
        self.db()
            .prepare_cached("SELECT message, pointer, file FROM pictures WHERE message = ?")
            .map_err(failed)?
            .query_row([row], picture)
            .optional()
            .map(|p| p.map(|(_, picture)| picture))
            .map_err(failed)
    }

    /// The pictures of a message, by row.
    pub fn pictures(&self, chat: &str, name: &Name) -> Result<Vec<(i64, Picture)>> {
        self.db()
            .prepare_cached(
                "SELECT message, pointer, file FROM pictures JOIN messages ON id = message WHERE chat = ? AND author = ? AND ts = ?
                ORDER BY part",
            )
            .map_err(failed)?
            .query_map(params![chat, name.author, int(name.ts)], picture)
            .map_err(failed)?
            .collect::<rusqlite::Result<_>>()
            .map_err(failed)
    }

    /// How many bytes the files of a message's pictures have.
    pub fn weight(&self, chat: &str, name: &Name) -> Result<u64> {
        self.db()
            .query_row(
                "SELECT coalesce(sum(length(file)), 0) FROM pictures JOIN messages ON id = message WHERE chat = ? AND author = ? AND ts = ?",
                params![chat, name.author, int(name.ts)],
                |r| r.get::<_, i64>(0),
            )
            .map(|n| n as u64)
            .map_err(failed)
    }

    /// Whether a message has files of which only the names are here.
    pub fn lacks_files(&self, chat: &str, name: &Name) -> Result<bool> {
        self.db()
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM messages WHERE chat = ? AND author = ? AND ts = ? AND part > 0
                AND id NOT IN (SELECT message FROM pictures))",
                params![chat, name.author, int(name.ts)],
                |r| r.get(0),
            )
            .map_err(failed)
    }

    /// Keeps a picture's file, unless its message is gone.
    pub fn keep_file(&self, row: i64, file: &[u8]) -> Result<()> {
        self.db().execute("UPDATE pictures SET file = ? WHERE message = ?", params![file, row]).map(drop).map_err(failed)
    }

    pub fn keep_pointer(&self, row: i64, pointer: &AttachmentPointer) -> Result<()> {
        self.db()
            .execute("UPDATE pictures SET pointer = ? WHERE message = ?", params![pointer.encode_to_vec(), row])
            .map(drop)
            .map_err(failed)
    }

    pub fn post(&self, chat: &str, job: &Job) -> Result<()> {
        put(&self.db(), chat, job).map_err(failed)
    }

    pub fn next_job(&self) -> Result<Option<(i64, String, Job)>> {
        self.db()
            .prepare_cached("SELECT id, chat, job FROM outbox ORDER BY id LIMIT 1")
            .map_err(failed)?
            .query_row([], |r| Ok((r.get(0)?, r.get(1)?, from_json(r, 2)?)))
            .optional()
            .map_err(failed)
    }

    pub fn done(&self, job: i64) -> Result<()> {
        self.db().execute("DELETE FROM outbox WHERE id = ?", [job]).map(drop).map_err(failed)
    }

    /// How far a message of ours got. It never goes back from delivered.
    pub fn sent(&self, chat: &str, me: &str, ts: u64, sent: &Sent) -> Result<()> {
        let db = self.db();
        db.execute(
            "UPDATE messages SET sent = ?4 WHERE chat = ?1 AND author = ?2 AND ts = ?3 AND sent != ?5",
            params![chat, me, int(ts), json(&Some(sent)), json(&Some(Sent::Delivered))],
        )
        .map_err(failed)?;
        if *sent == Sent::Accepted {
            db.execute(
                "UPDATE messages SET expires = coalesce(expires, ?4 + expire * 1000) WHERE chat = ?1 AND author = ?2 AND ts = ?3",
                params![chat, me, int(ts), int(now_ms())],
            )
            .map_err(failed)?;
        }
        Ok(())
    }

    /// How long a message of ours stays once it is sent. Set before, as a receipt can be faster than the answer to sending.
    pub fn stays(&self, chat: &str, me: &str, ts: u64, seconds: Option<u32>) -> Result<()> {
        self.db()
            .execute("UPDATE messages SET expire = ? WHERE chat = ? AND author = ? AND ts = ?", params![seconds, chat, me, int(ts)])
            .map(drop)
            .map_err(failed)
    }

    /// The timer of a chat with one person, and its version. `None` until the phone or a message has told.
    pub fn timer(&self, person: &str) -> Result<Option<(u32, u32)>> {
        let db = self.db();
        let get = |who: &str| {
            db.prepare_cached("SELECT seconds, version FROM timers WHERE person = ?")?
                .query_row([who], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()
        };
        // The phone lists everyone we ever wrote to. For others there is no timer until they send one.
        Ok(match get(person).map_err(failed)? {
            Some(timer) => Some(timer),
            None => get(ALL_TOLD).map_err(failed)?.map(|_| (0, 1)),
        })
    }

    /// An older version doesn't replace a newer one. Old apps give none, and are believed.
    pub fn learn_timers(&self, timers: &[Timer], all: bool) -> Result<()> {
        let mut db = self.db();
        let tx = db.transaction().map_err(failed)?;
        for t in timers {
            tx.execute("INSERT INTO timers VALUES (?1, ?2, coalesce(?3, 1)) ON CONFLICT DO UPDATE SET seconds = ?2, version = coalesce(?3, version)
                WHERE ?3 IS NULL OR ?3 >= version", params![t.person, t.seconds, t.version]).map_err(failed)?;
        }
        if all {
            tx.execute("INSERT OR IGNORE INTO timers VALUES (?, 0, 0)", [ALL_TOLD]).map_err(failed)?;
        }
        tx.commit().map_err(failed)
    }

    pub fn all_timers_told(&self) -> Result<bool> {
        self.db().query_row("SELECT EXISTS (SELECT 1 FROM timers WHERE person = ?)", [ALL_TOLD], |r| r.get(0)).map_err(failed)
    }

    /// Changes a message of ours, or puts back what a refused change took away.
    pub fn set_body(&self, chat: &str, name: &Name, body: &Body) -> Result<()> {
        set_body(&self.db(), chat, name, body).map_err(failed)
    }

    pub fn add_revision(&self, chat: &str, name: &Name, revision: u64) -> Result<()> {
        add_revision(&self.db(), chat, name, revision).map_err(failed)
    }

    /// What an edit replaces: the newest revision before it, or the message as first sent.
    pub fn revision_before(&self, chat: &str, name: &Name, revision: u64) -> Result<u64> {
        self.db()
            .query_row(
                "SELECT max(revision) FROM revisions WHERE chat = ? AND author = ? AND ts = ? AND revision < ?",
                params![chat, name.author, int(name.ts), int(revision)],
                |r| r.get::<_, Option<i64>>(0),
            )
            .map(|r| r.map_or(name.ts, |r| r as u64))
            .map_err(failed)
    }

    pub fn drop_revision(&self, chat: &str, author: &str, revision: u64) -> Result<()> {
        self.db()
            .execute("DELETE FROM revisions WHERE chat = ? AND author = ? AND revision = ?", params![chat, author, int(revision)])
            .map(drop)
            .map_err(failed)
    }

    /// Answers what `by` had there before.
    pub fn react(&self, chat: &str, target: &Name, by: &str, emoji: Option<&str>) -> Result<Option<String>> {
        react(&self.db(), chat, target, by, emoji).map_err(failed)
    }

    pub fn remove(&self, chat: &str, name: &Name) -> Result<()> {
        remove(&self.db(), chat, name).map(drop).map_err(failed)
    }

    /// Leaves only a mark of a message, once others have deleted it too.
    pub fn take_back(&self, chat: &str, name: &Name) -> Result<()> {
        take_back(&self.db(), chat, name).map(drop).map_err(failed)
    }

    /// Everything up to a row was read at `at`, from when on it may disappear. Answers what was news.
    pub fn read_up_to(&self, chat: &str, last: &Row, at: u64) -> Result<Vec<Name>> {
        read_up_to(&self.db(), chat, last, at).map_err(failed)
    }

    /// Takes in something that arrived. Answers the chats it changed. `admin`: it comes from an admin of the group.
    pub fn take(&self, chat: &str, me: &str, event: &Event, admin: bool) -> Result<Vec<String>> {
        let mut db = self.db();
        let tx = db.transaction().map_err(failed)?;
        let changed = take(&tx, chat, me, event, admin).map_err(failed)?;
        tx.commit().map_err(failed)?;
        Ok(changed)
    }

    /// Removes what has to disappear by now. Answers the chats that changed.
    pub fn expire(&self) -> Result<Vec<String>> {
        let mut db = self.db();
        let tx = db.transaction().map_err(failed)?;
        let gone: Vec<(String, String, i64)> = tx
            .prepare("DELETE FROM messages WHERE expires <= ? RETURNING chat, author, ts")
            .map_err(failed)?
            .query_map([int(now_ms())], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .map_err(failed)?
            .collect::<rusqlite::Result<_>>()
            .map_err(failed)?;
        for (chat, author, ts) in &gone {
            tx.execute("DELETE FROM revisions WHERE chat = ? AND author = ? AND ts = ?", params![chat, author, ts]).map_err(failed)?;
        }
        tx.commit().map_err(failed)?;
        let mut chats: Vec<String> = gone.into_iter().map(|g| g.0).collect();
        chats.sort();
        chats.dedup();
        Ok(chats)
    }

    pub fn next_expiry(&self) -> Result<Option<u64>> {
        self.db()
            .query_row("SELECT min(expires) FROM messages WHERE expires IS NOT NULL", [], |r| r.get::<_, Option<i64>>(0))
            .map(|t| t.map(|t| t as u64))
            .map_err(failed)
    }

    /// The names of people who are no contacts, as fetched from Signal. Empty for those who have none.
    pub fn names(&self) -> Result<Vec<(String, String)>> {
        self.db()
            .prepare_cached("SELECT person, name FROM names")
            .map_err(failed)?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(failed)?
            .collect::<rusqlite::Result<_>>()
            .map_err(failed)
    }

    /// Waits for the archive that this key opens until then, or says why there won't be one.
    pub fn expect_history(&self, archive: std::result::Result<(Key, u64), String>) -> Result<()> {
        let (state, key, until) = match archive {
            Ok((key, until)) => (History::Coming, Some(key), until),
            Err(why) => (History::Missing(why), None, 0),
        };
        self.db()
            .execute("INSERT OR REPLACE INTO history VALUES (1, ?, ?, ?, 0)", params![json(&state), key, int(until)])
            .map(drop)
            .map_err(failed)
    }

    pub fn history(&self) -> Result<History> {
        self.db()
            .query_row("SELECT state FROM history", [], |r| from_json(r, 0))
            .optional()
            .map(|h| h.unwrap_or(History::NotAsked))
            .map_err(failed)
    }

    /// The key of the archive that is still to be read, and until when to wait for it.
    pub fn expected(&self) -> Result<Option<(Key, u64)>> {
        self.db()
            .query_row("SELECT key, until FROM history WHERE key IS NOT NULL", [], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as u64)))
            .optional()
            .map_err(failed)
    }

    /// Adds what the archive's frames from `first` up to `next` hold, unless an earlier try did.
    pub fn import(&self, me: &str, first: u64, next: u64, past: &[Past]) -> Result<()> {
        let mut db = self.db();
        let tx = db.transaction().map_err(failed)?;
        if tx.execute("UPDATE history SET done = ? WHERE done = ?", params![int(next), int(first)]).map_err(failed)? > 0 {
            past.iter().try_for_each(|p| import(&tx, me, p)).map_err(failed)?;
        }
        tx.commit().map_err(failed)
    }

    /// Forgets the archive's key, and what only mattered while it was awaited.
    pub fn end_history(&self, state: &History) -> Result<()> {
        let mut db = self.db();
        let tx = db.transaction().map_err(failed)?;
        tx.execute("UPDATE history SET state = ?, key = NULL", [json(state)]).map_err(failed)?;
        tx.execute("DELETE FROM gone", []).map_err(failed)?;
        tx.commit().map_err(failed)?;
        // Or the key stays in the log beside the file, if only encrypted.
        db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(())).map_err(failed)
    }

    /// The groups that we had left before this device was linked.
    pub fn left_groups(&self) -> Result<Vec<String>> {
        self.db()
            .prepare_cached("SELECT chat FROM left_groups")
            .map_err(failed)?
            .query_map([], |r| r.get(0))
            .map_err(failed)?
            .collect::<rusqlite::Result<_>>()
            .map_err(failed)
    }

    pub fn keep_name(&self, person: &str, name: &str) -> Result<()> {
        self.db().execute("INSERT OR REPLACE INTO names VALUES (?, ?)", [person, name]).map(drop).map_err(failed)
    }
}

fn show(db: &Connection, chat: &str, master_key: Option<[u8; 32]>) -> rusqlite::Result<()> {
    db.prepare_cached("INSERT INTO chats VALUES (?1, ?2) ON CONFLICT DO UPDATE SET master_key = coalesce(?2, master_key)")?
        .execute(params![chat, master_key])
        .map(drop)
}

fn put(db: &Connection, chat: &str, job: &Job) -> rusqlite::Result<()> {
    db.execute("INSERT INTO outbox (chat, job) VALUES (?, ?)", [chat, &json(job)]).map(drop)
}

fn find(db: &Connection, chat: &str, name: &Name, part: u32) -> rusqlite::Result<Option<Row>> {
    let sql = format!(
        "SELECT {COLUMNS} FROM messages m WHERE chat = ?1 AND author = ?2 AND part = ?4 AND (expires IS NULL OR expires > ?5)
        AND ts = coalesce((SELECT ts FROM revisions WHERE chat = ?1 AND author = ?2 AND revision = ?3), ?3)"
    );
    db.prepare_cached(&sql)?.query_row(params![chat, name.author, int(name.ts), part, int(now_ms())], row).optional()
}

fn add(db: &Connection, chat: &str, me: &str, new: &New, sent: Option<Sent>, at: u64) -> rusqlite::Result<bool> {
    let mine = new.name.author == me;
    let unread = new.news && !mine;
    let expires = new.expire.zip(new.expire_from).map(|(t, from)| int(from.saturating_add(u64::from(t) * 1000)));
    let mut added = false;
    for (part, Part { body, picture }) in (0u32..).zip(&new.parts) {
        let first = part == 0;
        let row = db
            .prepare_cached(
                "INSERT OR IGNORE INTO messages
            (chat, at, author, ts, part, mine, body, quote, reactions, sent, unread, mention, expire, expires)
            VALUES (?, ?, ?, ?, ?, ?, ?, ?, '[]', ?, ?, ?, ?, ?)",
            )?
            .execute(params![
                chat,
                int(at),
                new.name.author,
                int(new.name.ts),
                part,
                mine,
                json(body),
                json(&new.quote.as_ref().filter(|_| first)),
                json(&sent),
                unread && first,
                unread && first && new.mentions_me,
                new.expire,
                expires,
            ])?;
        if row > 0 {
            added = true;
            if let Some(p) = picture {
                db.prepare_cached("INSERT INTO pictures VALUES (?, ?, ?)")?.execute(params![
                    db.last_insert_rowid(),
                    p.pointer.encode_to_vec(),
                    p.file
                ])?;
            }
        }
    }
    Ok(added)
}

/// What is here already stays as it is: it came later, or from an earlier try.
fn import(db: &Connection, me: &str, past: &Past) -> rusqlite::Result<()> {
    let name = |id: &str, name: &str| db.prepare_cached("INSERT OR IGNORE INTO names VALUES (?, ?)")?.execute([id, name]);
    match past {
        Past::Person { id, name: n } => name(id, n).map(drop),
        Past::Group { id, name: n, left } => {
            name(id, n)?;
            if *left {
                db.execute("INSERT OR IGNORE INTO left_groups VALUES (?)", [id])?;
            }
            Ok(())
        }
        Past::Timer(t) => {
            db.execute("INSERT OR IGNORE INTO timers VALUES (?, ?, coalesce(?, 1))", params![t.person, t.seconds, t.version]).map(drop)
        }
        Past::Message(old) => {
            let Old { chat, master_key, new, revisions, reactions, sent } = &**old;
            let Name { author, ts } = &new.name;
            let gone = db
                .prepare_cached("SELECT EXISTS (SELECT 1 FROM gone WHERE chat = ? AND author = ? AND ts = ?)")?
                .query_row(params![chat, author, int(*ts)], |r| r.get(0))?;
            if gone || !add(db, chat, me, new, sent.clone(), (*ts).min(now_ms()))? {
                return Ok(());
            }
            show(db, chat, *master_key)?;
            for &revision in revisions {
                add_revision(db, chat, &new.name, revision)?;
            }
            db.prepare_cached(
                "UPDATE messages SET reactions = ?, unread = unread * ?, mention = 0 WHERE chat = ? AND author = ? AND ts = ? AND part = 0",
            )?
            .execute(params![json(reactions), UNREAD_THERE, chat, author, int(*ts)])
            .map(drop)
        }
    }
}

fn set_body(db: &Connection, chat: &str, name: &Name, body: &Body) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE messages SET body = ? WHERE chat = ? AND author = ? AND ts = ? AND part = 0",
        params![json(body), chat, name.author, int(name.ts)],
    )
    .map(drop)
}

fn add_revision(db: &Connection, chat: &str, name: &Name, revision: u64) -> rusqlite::Result<()> {
    db.execute("INSERT OR IGNORE INTO revisions VALUES (?, ?, ?, ?)", params![chat, name.author, int(revision), int(name.ts)]).map(drop)
}

fn react(db: &Connection, chat: &str, target: &Name, by: &str, emoji: Option<&str>) -> rusqlite::Result<Option<String>> {
    let Some(mut row) = find(db, chat, target, 0)?.filter(|r| r.body != Body::Deleted) else { return Ok(None) };
    let was = row.reactions.iter().find(|(who, _)| who == by).map(|(_, emoji)| emoji.clone());
    row.reactions.retain(|(who, _)| who != by);
    row.reactions.extend(emoji.map(|e| (by.to_owned(), e.to_owned())));
    db.execute("UPDATE messages SET reactions = ? WHERE id = ?", params![json(&row.reactions), row.id])?;
    Ok(was)
}

fn remove(db: &Connection, chat: &str, name: &Name) -> rusqlite::Result<bool> {
    let Some(row) = find(db, chat, name, 0)? else { return Ok(false) };
    let ts = int(row.name.ts);
    db.execute("DELETE FROM messages WHERE chat = ? AND author = ? AND ts = ?", params![chat, name.author, ts])?;
    db.execute("DELETE FROM revisions WHERE chat = ? AND author = ? AND ts = ?", params![chat, name.author, ts])?;
    Ok(true)
}

/// Leaves a mark where the message was, and nothing of it.
fn take_back(db: &Connection, chat: &str, name: &Name) -> rusqlite::Result<bool> {
    let Some(row) = find(db, chat, name, 0)? else { return Ok(false) };
    let ts = int(row.name.ts);
    db.execute("DELETE FROM messages WHERE chat = ? AND author = ? AND ts = ? AND part > 0", params![chat, name.author, ts])?;
    db.execute(
        "UPDATE messages SET body = ?, quote = 'null', reactions = '[]', unread = 0, mention = 0 WHERE id = ?",
        params![json(&Body::Deleted), row.id],
    )?;
    db.execute("DELETE FROM pictures WHERE message = ?", [row.id])?;
    db.execute("DELETE FROM revisions WHERE chat = ? AND author = ? AND ts = ?", params![chat, name.author, ts])?;
    Ok(true)
}

/// The id of a message's last attachment, as naming a message means all of it.
fn last_part(db: &Connection, chat: &str, row: &Row) -> rusqlite::Result<i64> {
    db.query_row(
        "SELECT max(id) FROM messages WHERE chat = ? AND author = ? AND ts = ?",
        params![chat, row.name.author, int(row.name.ts)],
        |r| r.get(0),
    )
}

fn read_up_to(db: &Connection, chat: &str, last: &Row, at: u64) -> rusqlite::Result<Vec<Name>> {
    let last_id = last_part(db, chat, last)?;
    let up_to = params![chat, int(last.at), last_id];
    let news = db
        .prepare(&format!("SELECT {COLUMNS} FROM messages m WHERE chat = ? AND (at, id) <= (?, ?) AND unread"))?
        .query_map(up_to, row)?
        .map(|r| r.map(|r| Name { author: r.name.author, ts: r.latest }))
        .collect::<rusqlite::Result<Vec<_>>>()?;
    // Apart, as each has its index: a chat may hold years.
    db.execute(
        "UPDATE messages SET expires = ?4 + expire * 1000
        WHERE chat = ?1 AND (at, id) <= (?2, ?3) AND expires IS NULL AND expire IS NOT NULL AND NOT mine",
        params![chat, int(last.at), last_id, int(at)],
    )?;
    db.execute("UPDATE messages SET unread = 0, mention = 0 WHERE chat = ? AND (at, id) <= (?, ?) AND unread", up_to)?;
    Ok(news)
}

fn take(db: &Connection, chat: &str, me: &str, event: &Event, admin: bool) -> rusqlite::Result<Vec<String>> {
    let changed = match event {
        Event::Message(new) => {
            let sent = (new.name.author == me).then_some(Sent::Accepted);
            db.execute("INSERT OR IGNORE INTO chats VALUES (?, NULL)", [chat])?;
            // A clock that runs ahead must not keep a message at the end for ever.
            add(db, chat, me, new, sent, new.name.ts.min(now_ms()))?
        }
        Event::Edit { by, target, revision, text } => {
            let name = Name { author: by.clone(), ts: *target };
            match find(db, chat, &name, 0)? {
                Some(row) if matches!(row.body, Body::Text { .. }) => {
                    // One that was overtaken by a later one is only remembered.
                    if *revision > row.latest {
                        set_body(db, chat, &row.name, &Body::text(text))?;
                    }
                    add_revision(db, chat, &row.name, *revision)?;
                    true
                }
                _ => false,
            }
        }
        Event::React { by, target, emoji } => {
            react(db, chat, target, by, emoji.as_deref())?;
            true
        }
        Event::Delete { target } => take_back(db, chat, target)?,
        Event::AdminDelete { target, .. } => admin && take_back(db, chat, target)?,
        // Receipts come from a person, and may be about messages in any group they are in.
        Event::Delivered { stamps } => {
            let mut chats = Vec::new();
            for &ts in stamps {
                chats.extend(db.prepare_cached("UPDATE messages SET sent = ?1, expires = coalesce(expires, ?4 + expire * 1000) WHERE author = ?2 AND sent != ?1 AND
                    (ts = ?3 OR EXISTS (SELECT 1 FROM revisions r WHERE r.chat = messages.chat AND r.author = ?2 AND r.revision = ?3 AND r.ts = messages.ts))
                    RETURNING chat")?
                    .query_map(params![json(&Some(Sent::Delivered)), me, int(ts), int(now_ms())], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?);
            }
            chats.dedup();
            return Ok(chats);
        }
        Event::Read { messages, at } => {
            let mut chats = Vec::new();
            for name in messages {
                let found: Vec<String> = db
                    .prepare_cached(
                        "SELECT chat FROM messages WHERE author = ?1 AND ts = ?2
                    UNION SELECT chat FROM revisions WHERE author = ?1 AND revision = ?2",
                    )?
                    .query_map(params![name.author, int(name.ts)], |r| r.get(0))?
                    .collect::<rusqlite::Result<_>>()?;
                for chat in found {
                    if let Some(row) = find(db, &chat, name, 0)?
                        && !read_up_to(db, &chat, &row, *at)?.is_empty()
                    {
                        chats.push(chat);
                    }
                }
            }
            chats.sort();
            chats.dedup();
            return Ok(chats);
        }
        Event::Forget { messages } => {
            let mut any = false;
            for name in messages {
                any |= remove(db, chat, name)?;
            }
            any
        }
        Event::ForgetChat { newest } => {
            let mut last: Option<Row> = None;
            for name in newest {
                last = last.into_iter().chain(find(db, chat, name, 0)?).max_by_key(|r| (r.at, r.id));
            }
            match last {
                Some(last) => {
                    db.execute(
                        "DELETE FROM messages WHERE chat = ? AND (at, id) <= (?, ?)",
                        params![chat, int(last.at), last_part(db, chat, &last)?],
                    )? > 0
                }
                None => false,
            }
        }
        Event::People => false,
    };
    Ok(if changed { vec![chat.to_owned()] } else { vec![] })
}
