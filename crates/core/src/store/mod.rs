//! The local database (SQLCipher). Everything the window shows comes from here; the servers are
//! brought up to date afterwards.

mod list;
mod tags;

use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use rusqlite::{Connection, OptionalExtension, Row as SqlRow, params};

use crate::model::{Account, Flags, Folder, Op, Parsed};
use crate::{Error, Result};

pub use list::{Action, Head, Undo};

pub struct Store {
    write: Mutex<Connection>,
    /// A second connection, so that drawing the window never waits for a sync.
    read: Mutex<Connection>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn connect(path: &Path, key: &str) -> Result<Connection> {
    let c = Connection::open(path)?;
    // A raw 256-bit key: no key derivation on every start.
    c.execute_batch(&format!("PRAGMA key = \"x'{key}'\";"))?;
    c.query_row("SELECT count(*) FROM sqlite_master", [], |_| Ok(()))
        .map_err(|_| Error::new("The mail database cannot be opened with the key in the keyring"))?;
    c.execute_batch(
        "PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON;
         PRAGMA busy_timeout = 5000; PRAGMA cache_size = -32000; PRAGMA temp_store = MEMORY;",
    )?;
    c.set_prepared_statement_cache_capacity(64);
    Ok(c)
}

pub(crate) fn account_row(r: &SqlRow) -> rusqlite::Result<Account> {
    let id: i64 = r.get(0)?;
    let data: String = r.get(1)?;
    let mut a: Account = serde_json::from_str(&data).unwrap_or_default();
    a.id = id;
    Ok(a)
}

/// A free id for a message sent at `date`.
fn new_id(c: &Connection, date: i64) -> rusqlite::Result<i64> {
    let mut date = date.clamp(0, 1 << 40);
    loop {
        let base = date * 4096;
        let last: Option<i64> =
            c.prepare_cached("SELECT max(id) FROM messages WHERE id >= ?1 AND id < ?1 + 4096")?.query_row([base], |r| r.get(0))?;
        match last {
            None => return Ok(base),
            Some(l) if l < base + 4095 => return Ok(l + 1),
            _ => date += 1,
        }
    }
}

fn index(c: &Connection, id: i64, p: &Parsed) -> rusqlite::Result<()> {
    c.prepare_cached("DELETE FROM search WHERE rowid = ?1")?.execute([id])?;
    c.prepare_cached("INSERT INTO search(rowid, subject, sender, recipients, body) VALUES (?1, ?2, ?3, ?4, ?5)")?.execute(params![
        id,
        p.subject,
        format!("{} {}", p.from_name, p.from_addr),
        format!("{} {}", p.recipients, p.cc),
        p.text
    ])?;
    Ok(())
}

impl Store {
    /// `key` is 64 hex digits.
    pub fn open(path: &Path, key: &str) -> Result<Self> {
        if key.len() != 64 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(Error::new("The database key is damaged"));
        }
        let mut write = connect(path, key)?;
        let version: i64 = write.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        match version {
            0 | 1 => {
                let t = write.transaction()?;
                if version == 0 {
                    t.execute_batch(include_str!("schema.sql"))?;
                }
                t.execute_batch(include_str!("tags.sql"))?;
                t.execute_batch("PRAGMA user_version = 2")?;
                t.commit()?;
            }
            2 => {}
            _ => return Err(Error::new("This mail database was made by a newer version of Simple Mail")),
        }
        write.execute_batch(include_str!("insight.sql"))?;
        Ok(Store { read: Mutex::new(connect(path, key)?), write: Mutex::new(write) })
    }

    pub(crate) fn read<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        f(&lock(&self.read))
    }

    /// One transaction: all of it happens, or none.
    pub(crate) fn write<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let mut c = lock(&self.write);
        let t = c.transaction()?;
        let out = f(&t)?;
        t.commit()?;
        Ok(out)
    }

    // ---------- settings ----------

    pub fn setting(&self, key: &str) -> Result<Option<String>> {
        self.read(|c| Ok(c.query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| r.get(0)).optional()?))
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.write(|c| {
            c.execute("INSERT INTO settings VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = ?2", params![key, value])?;
            Ok(())
        })
    }

    // ---------- accounts ----------

    pub fn accounts(&self) -> Result<Vec<Account>> {
        self.read(|c| {
            Ok(c.prepare_cached("SELECT id, data FROM accounts ORDER BY id")?
                .query_map([], account_row)?
                .collect::<rusqlite::Result<_>>()?)
        })
    }

    pub fn account(&self, id: i64) -> Result<Account> {
        self.read(|c| {
            c.query_row("SELECT id, data FROM accounts WHERE id = ?1", [id], account_row)
                .optional()?
                .ok_or_else(|| Error::new("That account no longer exists"))
        })
    }

    pub fn add_account(&self, a: &Account) -> Result<i64> {
        self.write(|c| {
            c.execute("INSERT INTO accounts(data) VALUES (?1)", [serde_json::to_string(a)?])?;
            Ok(c.last_insert_rowid())
        })
    }

    pub fn save_account(&self, a: &Account) -> Result<()> {
        self.write(|c| {
            c.execute("UPDATE accounts SET data = ?2 WHERE id = ?1", params![a.id, serde_json::to_string(a)?])?;
            Ok(())
        })
    }

    pub fn remove_account(&self, id: i64) -> Result<()> {
        self.write(|c| {
            c.execute("DELETE FROM accounts WHERE id = ?1", [id])?;
            Ok(())
        })
    }

    // ---------- folders ----------

    pub fn folders(&self) -> Result<Vec<Folder>> {
        self.read(|c| {
            let mut s = c.prepare_cached(
                "SELECT f.id, f.account_id, f.name, f.label, f.role,
                        (SELECT count(*) FROM messages m WHERE m.folder_id = f.id AND m.seen = 0 AND m.snoozed <= ?1)
                 FROM folders f ORDER BY f.account_id, f.label COLLATE NOCASE",
            )?;
            let rows = s.query_map([crate::now()], |r| {
                Ok(Folder { id: r.get(0)?, account_id: r.get(1)?, name: r.get(2)?, label: r.get(3)?, role: r.get(4)?, unread: r.get(5)? })
            })?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
    }

    /// Makes the local folder list match the server's. Returns (id, name, role) for each.
    pub fn set_folders(&self, account: i64, folders: &[(String, String, String)]) -> Result<Vec<(i64, String, String)>> {
        self.write(|c| {
            let existing: Vec<(i64, String)> = c
                .prepare("SELECT id, name FROM folders WHERE account_id = ?1")?
                .query_map([account], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            for (id, name) in existing {
                if !folders.iter().any(|f| f.0 == name) {
                    c.execute("DELETE FROM folders WHERE id = ?1", [id])?;
                }
            }
            let mut out = Vec::new();
            for (name, label, role) in folders {
                let id: i64 = c.query_row(
                    "INSERT INTO folders(account_id, name, label, role) VALUES (?1, ?2, ?3, ?4)
                     ON CONFLICT(account_id, name) DO UPDATE SET label = ?3, role = ?4 RETURNING id",
                    params![account, name, label, role],
                    |r| r.get(0),
                )?;
                out.push((id, name.clone(), role.clone()));
            }
            Ok(out)
        })
    }

    /// Carries renamed folders over in place, so their mail isn't downloaded again.
    pub fn rename_folders(&self, renames: &[(i64, String)]) -> Result<()> {
        self.write(|c| {
            for (id, name) in renames {
                c.execute("UPDATE history SET folder = ?2 WHERE folder = (SELECT name FROM folders WHERE id = ?1)", params![id, name])?;
                c.execute("UPDATE folders SET name = ?2 WHERE id = ?1", params![id, name])?;
            }
            Ok(())
        })
    }

    /// Makes changes still waiting for Undo go to the server now.
    pub fn hurry_ops(&self, account: i64) -> Result<()> {
        self.write(|c| {
            c.execute("UPDATE ops SET after = 0 WHERE account_id = ?1", [account])?;
            Ok(())
        })
    }

    /// (uidvalidity, modseq, whether a first sync has finished).
    pub fn folder_state(&self, folder: i64) -> Result<(u32, u64, bool)> {
        self.read(|c| {
            Ok(c.query_row("SELECT uidvalidity, modseq, synced FROM folders WHERE id = ?1", [folder], |r| {
                Ok((r.get::<_, i64>(0)? as u32, r.get::<_, i64>(1)? as u64, r.get::<_, i64>(2)? != 0))
            })?)
        })
    }

    pub fn set_folder_state(&self, folder: i64, uidvalidity: u32, modseq: u64, synced: bool) -> Result<()> {
        self.write(|c| {
            c.execute(
                "UPDATE folders SET uidvalidity = ?2, modseq = ?3, synced = ?4 WHERE id = ?1",
                params![folder, uidvalidity, modseq as i64, synced],
            )?;
            Ok(())
        })
    }

    /// The server renumbered the folder: everything local about it is stale.
    pub fn clear_folder(&self, folder: i64) -> Result<()> {
        self.write(|c| {
            c.execute("DELETE FROM messages WHERE folder_id = ?1", [folder])?;
            c.execute("UPDATE folders SET modseq = 0, synced = 0 WHERE id = ?1", [folder])?;
            Ok(())
        })
    }

    // ---------- messages ----------

    pub fn uids(&self, folder: i64) -> Result<Vec<u32>> {
        self.read(|c| {
            let mut s = c.prepare_cached("SELECT uid FROM messages WHERE folder_id = ?1 AND uid IS NOT NULL")?;
            Ok(s.query_map([folder], |r| r.get::<_, i64>(0).map(|u| u as u32))?.collect::<rusqlite::Result<_>>()?)
        })
    }

    /// Stores a batch from one folder and returns the ids of the messages that are new here.
    pub fn insert(&self, account: i64, folder: i64, batch: &[(u32, Parsed, Flags, Option<Vec<u8>>)]) -> Result<Vec<i64>> {
        self.write(|c| {
            let mut new = Vec::new();
            for (uid, p, flags, raw) in batch {
                // A message moved here by the person is already stored, waiting for its number.
                let moved: Option<i64> = c
                    .prepare_cached("SELECT id FROM messages WHERE account_id = ?1 AND message_id = ?2 AND folder_id = ?3 AND uid IS NULL")?
                    .query_row(params![account, p.message_id, folder], |r| r.get(0))
                    .optional()?;
                if let Some(id) = moved {
                    c.execute("UPDATE messages SET uid = ?2 WHERE id = ?1", params![id, uid])?;
                    continue;
                }
                let id = new_id(c, p.date)?;
                let done = c
                    .prepare_cached(
                        "INSERT OR IGNORE INTO messages(id, account_id, folder_id, uid, message_id, thread, subject, from_name, from_addr,
                           recipients, cc, date, size, seen, flagged, answered, attach, snippet, list_id, unsubscribe, auth)
                         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21)",
                    )?
                    .execute(params![
                        id,
                        account,
                        folder,
                        uid,
                        p.message_id,
                        p.thread,
                        p.subject,
                        p.from_name,
                        p.from_addr,
                        p.recipients,
                        p.cc,
                        p.date,
                        p.size,
                        flags.seen,
                        flags.flagged,
                        flags.answered,
                        p.attach,
                        p.snippet,
                        p.list_id,
                        p.unsubscribe,
                        p.auth
                    ])?;
                if done == 0 {
                    continue;
                }
                index(c, id, p)?;
                if let Some(raw) = raw {
                    c.execute("INSERT INTO raw VALUES (?1, ?2)", params![id, raw])?;
                    c.execute("UPDATE messages SET has_raw = 1 WHERE id = ?1", [id])?;
                }
                if p.list_id.is_empty() && !p.from_addr.is_empty() {
                    c.prepare_cached(
                        "INSERT INTO contacts VALUES (?1, ?2, 1, ?3) ON CONFLICT(addr) DO UPDATE SET
                           weight = weight + 1, seen = max(seen, ?3), name = CASE WHEN ?2 = '' THEN name ELSE ?2 END",
                    )?
                    .execute(params![p.from_addr.to_lowercase(), p.from_name, p.date])?;
                }
                new.push(id);
            }
            Ok(new)
        })
    }

    /// Adds the downloaded message to headers already stored.
    pub fn set_raw(&self, id: i64, raw: &[u8], p: &Parsed) -> Result<()> {
        self.write(|c| {
            if c.execute(
                "UPDATE messages SET has_raw = 1, attach = ?2, snippet = ?3, auth = ?4 WHERE id = ?1",
                params![id, p.attach, p.snippet, p.auth],
            )? == 1
            {
                c.execute("INSERT OR REPLACE INTO raw VALUES (?1, ?2)", params![id, raw])?;
                index(c, id, p)?;
            }
            Ok(())
        })
    }

    pub fn raw(&self, id: i64) -> Result<Option<Vec<u8>>> {
        self.read(|c| Ok(c.query_row("SELECT data FROM raw WHERE id = ?1", [id], |r| r.get(0)).optional()?))
    }

    /// Messages of a folder still to be downloaded, newest first, sent at or after `since`.
    pub fn without_raw(&self, folder: i64, since: i64, limit: usize) -> Result<Vec<(i64, u32)>> {
        self.read(|c| {
            let mut s = c.prepare_cached(
                "SELECT id, uid FROM messages WHERE folder_id = ?1 AND has_raw = 0 AND uid IS NOT NULL AND date >= ?2 AND size <= 26214400
                 ORDER BY id DESC LIMIT ?3",
            )?;
            Ok(s.query_map(params![folder, since, limit as i64], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as u32)))?
                .collect::<rusqlite::Result<_>>()?)
        })
    }

    pub fn remove_uids(&self, folder: i64, uids: &[u32]) -> Result<()> {
        self.write(|c| {
            let mut s = c.prepare_cached("DELETE FROM messages WHERE folder_id = ?1 AND uid = ?2")?;
            for uid in uids {
                s.execute(params![folder, uid])?;
            }
            Ok(())
        })
    }

    /// Flags as the server has them. `keep` lists uids with changes still on their way there.
    pub fn set_server_flags(&self, folder: i64, flags: &[(u32, Flags)], keep: &std::collections::HashSet<u32>) -> Result<bool> {
        self.write(|c| {
            let mut s = c.prepare_cached(
                "UPDATE messages SET seen = ?3, flagged = ?4, answered = ?5
                 WHERE folder_id = ?1 AND uid = ?2 AND (seen != ?3 OR flagged != ?4 OR answered != ?5)",
            )?;
            let mut changed = 0;
            for (uid, f) in flags {
                if !keep.contains(uid) {
                    changed += s.execute(params![folder, uid, f.seen, f.flagged, f.answered])?;
                }
            }
            Ok(changed > 0)
        })
    }

    // ---------- the queue of changes for the server ----------

    /// Changes whose time has come, oldest first.
    pub fn due_ops(&self, account: i64) -> Result<Vec<(i64, Op, u32)>> {
        self.read(|c| {
            let mut s = c.prepare_cached("SELECT id, data, attempts FROM ops WHERE account_id = ?1 AND after <= ?2 ORDER BY id")?;
            let rows = s.query_map(params![account, crate::now()], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)? as u32))
            })?;
            let mut out = Vec::new();
            for row in rows {
                let (id, data, attempts) = row?;
                out.push((id, serde_json::from_str(&data)?, attempts));
            }
            Ok(out)
        })
    }

    /// When the next waiting change is due.
    pub fn next_op_at(&self, account: i64) -> Result<Option<i64>> {
        self.read(|c| Ok(c.query_row("SELECT min(after) FROM ops WHERE account_id = ?1", [account], |r| r.get(0))?))
    }

    pub fn finish_op(&self, id: i64) -> Result<()> {
        self.write(|c| {
            c.execute("DELETE FROM ops WHERE id = ?1", [id])?;
            Ok(())
        })
    }

    pub fn fail_op(&self, id: i64, error: &str) -> Result<()> {
        self.write(|c| {
            c.execute(
                "UPDATE ops SET attempts = attempts + 1, error = ?2, after = ?3 + 60 * attempts WHERE id = ?1",
                params![id, error, crate::now()],
            )?;
            Ok(())
        })
    }

    /// Uids in a folder that a waiting change is about to move or alter.
    pub fn pending_uids(&self, account: i64, folder: &str) -> Result<std::collections::HashSet<u32>> {
        self.read(|c| {
            let mut s = c.prepare_cached("SELECT data FROM ops WHERE account_id = ?1")?;
            let mut out = std::collections::HashSet::new();
            for data in s.query_map([account], |r| r.get::<_, String>(0))? {
                let op: Op = serde_json::from_str(&data?)?;
                if op.source().0 == folder {
                    out.insert(op.source().1);
                }
            }
            Ok(out)
        })
    }
}
