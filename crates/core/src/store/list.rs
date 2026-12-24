//! Lists, search, conversations, and what the person does with them.

use std::collections::HashSet;

use rusqlite::{Connection, OptionalExtension, Row as SqlRow, ToSql, params, params_from_iter};
use serde::{Deserialize, Serialize};

use super::Store;
use crate::insight::{self, AUTOMATED};
use crate::model::{Op, Row};
use crate::{Error, Result, now};

const COLUMNS: &str = "m.id, m.account_id, m.thread, m.subject, m.from_name, m.from_addr, m.recipients, m.date, m.snippet, m.nudge,
    m.list_id != '' OR m.unsubscribe != '', coalesce((SELECT level FROM importance i WHERE i.id = m.id), 1)";

/// Changes wait this long before going to the server, so that Undo usually never leaves this computer.
pub const UNDO_SECONDS: i64 = 6;

fn row(r: &SqlRow) -> rusqlite::Result<Row> {
    Ok(Row {
        id: r.get(0)?,
        account_id: r.get(1)?,
        thread: r.get(2)?,
        subject: r.get(3)?,
        from_name: r.get(4)?,
        from_addr: r.get(5)?,
        recipients: r.get(6)?,
        date: r.get(7)?,
        snippet: r.get(8)?,
        nudge: r.get(9)?,
        kind: insight::kind(r.get(10)?, &r.get::<_, String>(5)?),
        level: r.get(11)?,
        count: 1,
        unread: false,
        flagged: false,
        attach: false,
        answered: false,
        tags: Vec::new(),
    })
}

/// Reads rows, newest first, until `limit` different conversations are collected.
fn conversations(c: &Connection, sql: &str, args: &[&dyn ToSql], limit: usize, out: &mut Vec<Row>) -> Result<()> {
    let mut s = c.prepare_cached(sql)?;
    let mut rows = s.query(params_from_iter(args.iter()))?;
    let mut seen = HashSet::new();
    while let Some(r) = rows.next()? {
        let r = row(r)?;
        if seen.insert((r.account_id, r.thread.clone())) {
            out.push(r);
            if seen.len() >= limit {
                break;
            }
        }
    }
    Ok(())
}

fn finish(c: &Connection, mut rows: Vec<Row>, limit: usize) -> Result<Vec<Row>> {
    let mut seen = HashSet::new();
    rows.retain(|r| seen.insert((r.account_id, r.thread.clone())));
    rows.truncate(limit);
    let mut s = c.prepare_cached(
        "SELECT count(DISTINCT message_id), max(seen = 0), max(flagged), max(attach), max(answered)
         FROM messages WHERE account_id = ?1 AND thread = ?2",
    )?;
    for r in &mut rows {
        (r.count, r.unread, r.flagged, r.attach, r.answered) =
            s.query_row(params![r.account_id, r.thread], |x| Ok((x.get(0)?, x.get(1)?, x.get(2)?, x.get(3)?, x.get(4)?)))?;
    }
    let mut s = c.prepare_cached(
        "SELECT DISTINCT t.tag FROM messages m JOIN tagged t ON t.message_id = m.message_id
         WHERE m.account_id = ?1 AND m.thread = ?2 ORDER BY t.tag",
    )?;
    for r in &mut rows {
        r.tags = s.query_map(params![r.account_id, r.thread], |x| x.get(0))?.collect::<rusqlite::Result<_>>()?;
    }
    Ok(rows)
}

fn folder_ids(c: &Connection, roles: &[&str], account: Option<i64>) -> Result<Vec<i64>> {
    let mut s = c.prepare_cached("SELECT id, role, account_id FROM folders")?;
    let all = s
        .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(all.into_iter().filter(|f| roles.contains(&f.1.as_str()) && account.is_none_or(|a| a == f.2)).map(|f| f.0).collect())
}

/// The words of a query; quotes keep spaces inside one.
fn tokens(query: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let (mut token, mut quoted) = (String::new(), false);
    for ch in query.chars() {
        match ch {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => tokens.push(std::mem::take(&mut token)),
            c => token.push(c),
        }
    }
    tokens.push(token);
    tokens.retain(|t| !t.is_empty());
    tokens
}

const LIST: &str = "(m.list_id != '' OR m.unsubscribe != '')";

/// The SQL for an operator that narrows any list: `is:`, `has:`, `tag:`, `before:`, `after:`,
/// `newer:7d`, `older:30d`, `larger:5` (MB), and for lists `from:`, `to:` and `subject:`.
fn condition(key: &str, value: &str) -> Option<String> {
    let key = key.to_ascii_lowercase();
    // Doubling the quote is all a string in SQLite needs.
    let text = || (!value.is_empty() && !value.contains('\0')).then(|| value.to_lowercase().replace('\'', "''"));
    // ponytail: SQLite lowers only a-z, so "É" in a name matches just "é" typed as it is written.
    let holds = |column: &str| Some(format!("instr(lower({column}), '{}') > 0", text()?));
    let days = || Some(now() - value.strip_suffix('d').unwrap_or(value).parse::<u32>().ok()? as i64 * 86_400);
    let date = || chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d").ok()?.and_hms_opt(0, 0, 0).map(|d| d.and_utc().timestamp());
    Some(match key.as_str() {
        "has" if value.starts_with("attach") => "m.attach = 1".into(),
        "is" if value == "unread" => "m.seen = 0".into(),
        "is" if value == "read" => "m.seen = 1".into(),
        "is" if value == "starred" => "m.flagged = 1".into(),
        "is" if value == "important" => "m.id IN (SELECT id FROM importance WHERE level = 2)".into(),
        "is" if value == "low" => "m.id IN (SELECT id FROM importance WHERE level = 0)".into(),
        // Asked, and nothing sent in the conversation since.
        "is" if value == "waiting" => "m.answered = 0 AND m.id IN (SELECT id FROM importance WHERE asks = 1)
            AND NOT EXISTS (SELECT 1 FROM messages s JOIN folders sf ON sf.id = s.folder_id
                            WHERE s.account_id = m.account_id AND s.thread = m.thread AND s.date >= m.date AND sf.role = 'sent')"
            .into(),
        "is" if value == "list" => LIST.into(),
        "is" if value == "people" => {
            let machines: String = AUTOMATED.iter().map(|word| format!(" AND m.from_addr NOT LIKE '%{word}%@%'")).collect();
            format!("NOT {LIST}{machines}")
        }
        "from" => holds("m.from_name || ' ' || m.from_addr")?,
        "to" => holds("m.recipients || ' ' || m.cc")?,
        "subject" => holds("m.subject")?,
        "newer" => format!("m.date >= {}", days()?),
        "older" => format!("m.date < {}", days()?),
        "larger" => format!("m.size > {}", value.parse::<u32>().ok()? as i64 * 1_000_000),
        "tag" if !value.contains('\0') => {
            format!("m.message_id IN (SELECT message_id FROM tagged WHERE tag = '{}')", value.replace('\'', "''"))
        }
        "before" => format!("m.date < {}", date()?),
        "after" => format!("m.date >= {}", date()?),
        _ => return None,
    })
}

/// Words and operators typed in the search box, as a full-text expression plus SQL conditions.
pub(crate) fn parse_query(query: &str) -> (String, Vec<String>) {
    let mut words = Vec::new();
    let mut filters = vec![];
    let mut in_folder = false;
    let quote = |text: &str| format!("\"{}\"*", text.replace('"', "\"\""));
    for t in &tokens(query) {
        let (key, value) = t.split_once(':').unwrap_or(("", t));
        let searchable = value.chars().any(char::is_alphanumeric);
        match key.to_ascii_lowercase().as_str() {
            "from" if searchable => words.push(format!("sender : {}", quote(value))),
            "to" if searchable => words.push(format!("recipients : {}", quote(value))),
            "subject" if searchable => words.push(format!("subject : {}", quote(value))),
            "in" if ["inbox", "sent", "drafts", "trash", "spam", "archive", "all"].contains(&value) => {
                in_folder = true;
                filters.push(format!("m.folder_id IN (SELECT id FROM folders WHERE role = '{value}')"));
            }
            _ => match condition(key, value) {
                Some(sql) => filters.push(sql),
                None if t.chars().any(char::is_alphanumeric) => words.push(quote(t)),
                None => {}
            },
        }
    }
    if !in_folder {
        filters.push("m.folder_id NOT IN (SELECT id FROM folders WHERE role IN ('trash', 'spam'))".into());
    }
    (words.join(" "), filters)
}

#[derive(Debug, Clone, Serialize)]
pub struct Head {
    pub id: i64,
    pub account_id: i64,
    pub from_name: String,
    pub from_addr: String,
    pub recipients: String,
    pub cc: String,
    pub date: i64,
    pub subject: String,
    pub snippet: String,
    pub message_id: String,
    pub unread: bool,
    pub flagged: bool,
    pub attach: bool,
    pub role: String,
    pub unsubscribe: String,
    pub auth: String,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Action {
    Read {
        on: bool,
    },
    Star {
        on: bool,
    },
    Archive,
    Trash,
    Spam,
    /// Back to the inbox.
    Inbox,
    Move {
        folder: i64,
    },
    Label {
        folder: i64,
    },
    Snooze {
        until: i64,
    },
    Tag {
        tag: String,
    },
    Untag {
        tag: String,
    },
    /// For good: only offered in Trash and Spam.
    Delete,
}

#[derive(Debug, Clone)]
struct Msg {
    id: i64,
    account: i64,
    folder: i64,
    folder_name: String,
    role: String,
    uid: Option<u32>,
    message_id: String,
    from_addr: String,
    seen: bool,
    flagged: bool,
    snoozed: i64,
}

const MSG: &str = "SELECT m.id, m.account_id, m.folder_id, f.name, f.role, m.uid, m.message_id, m.from_addr, m.seen, m.flagged, m.snoozed
                   FROM messages m JOIN folders f ON f.id = m.folder_id";

fn msg(r: &SqlRow) -> rusqlite::Result<Msg> {
    Ok(Msg {
        id: r.get(0)?,
        account: r.get(1)?,
        folder: r.get(2)?,
        folder_name: r.get(3)?,
        role: r.get(4)?,
        uid: r.get::<_, Option<i64>>(5)?.map(|u| u as u32),
        message_id: r.get(6)?,
        from_addr: r.get(7)?,
        seen: r.get(8)?,
        flagged: r.get(9)?,
        snoozed: r.get(10)?,
    })
}

/// How to take an action back.
#[derive(Debug, Default)]
pub struct Undo {
    rows: Vec<(Msg, Vec<i64>)>,
    /// (Message-ID, tag, whether the action added it).
    tags: Vec<(String, String, bool)>,
}

impl Undo {
    pub fn count(&self) -> usize {
        self.rows.len() + self.tags.len()
    }

    /// Adds what was done afterwards, to be taken back together.
    pub fn and(&mut self, later: Undo) {
        self.rows.extend(later.rows);
        self.tags.extend(later.tags);
    }
}

fn by_id(c: &Connection, id: i64) -> Result<Option<Msg>> {
    Ok(c.prepare_cached(&format!("{MSG} WHERE m.id = ?1"))?.query_row([id], msg).optional()?)
}

fn thread_of(c: &Connection, id: i64) -> Result<Vec<Msg>> {
    let Some((account, thread)) = c
        .query_row("SELECT account_id, thread FROM messages WHERE id = ?1", [id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
        .optional()?
    else {
        return Ok(vec![]);
    };
    let mut s = c.prepare_cached(&format!("{MSG} WHERE m.account_id = ?1 AND m.thread = ?2"))?;
    Ok(s.query_map(params![account, thread], msg)?.collect::<rusqlite::Result<_>>()?)
}

fn push(c: &Connection, account: i64, op: &Op, after: i64) -> Result<i64> {
    c.execute("INSERT INTO ops(account_id, data, after) VALUES (?1, ?2, ?3)", params![account, serde_json::to_string(op)?, after])?;
    Ok(c.last_insert_rowid())
}

/// The folder of this account with the first of `roles` that exists.
fn role_folder(c: &Connection, account: i64, roles: &[&str]) -> Result<(i64, String)> {
    for role in roles {
        let found = c
            .query_row("SELECT id, name FROM folders WHERE account_id = ?1 AND role = ?2", params![account, role], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .optional()?;
        if let Some(found) = found {
            return Ok(found);
        }
    }
    Err(Error::new(format!("This account has no {} folder", roles[0])))
}

fn folder_name(c: &Connection, id: i64, account: i64) -> Result<String> {
    c.query_row("SELECT name FROM folders WHERE id = ?1 AND account_id = ?2", params![id, account], |r| r.get(0))
        .optional()?
        .ok_or_else(|| Error::new("That folder belongs to another account"))
}

/// Local move now; the server's follows. A message whose earlier move has not reached the server
/// yet has no number there, so the waiting change is redirected instead.
fn relocate(c: &Connection, m: &Msg, dest: (i64, &str), after: i64) -> Result<Option<i64>> {
    if m.folder == dest.0 {
        return Ok(None);
    }
    let op = match m.uid {
        Some(uid) => Some(push(c, m.account, &Op::Move { folder: m.folder_name.clone(), uid, dest: dest.1.into() }, after)?),
        None => return Err(Error::new("That message is still being moved. Try again in a moment")),
    };
    c.execute("UPDATE messages SET folder_id = ?2, uid = NULL, snoozed = 0, nudge = 0 WHERE id = ?1", params![m.id, dest.0])?;
    Ok(op)
}

fn set_flag(c: &Connection, m: &Msg, column: &str, flag: &str, on: bool, after: i64) -> Result<Option<i64>> {
    c.execute(&format!("UPDATE messages SET {column} = ?2 WHERE id = ?1"), params![m.id, on])?;
    match m.uid {
        Some(uid) => Ok(Some(push(c, m.account, &Op::Flags { folder: m.folder_name.clone(), uid, flag: flag.into(), on }, after)?)),
        None => Ok(None),
    }
}

fn remember(c: &Connection, m: &Msg, action: &str, folder: &str) -> Result<()> {
    c.prepare_cached("INSERT OR REPLACE INTO history VALUES (?1, ?2, ?3, ?4, ?5, ?6)")?.execute(params![
        m.message_id,
        m.from_addr.to_lowercase(),
        action,
        folder,
        !m.seen,
        now()
    ])?;
    Ok(())
}

impl Store {
    /// A page of conversations. `view` is `inbox`, `unread`, `starred`, `snoozed`, `sent`,
    /// `drafts`, `trash`, `spam`, `archive`, `all`, `folder:<id>` or `tag:<name>`. `filter` narrows it
    /// with the search operators (`is:unread tag:work`).
    pub fn list(&self, view: &str, account: Option<i64>, filter: &str, limit: usize) -> Result<Vec<Row>> {
        let narrow: String = tokens(filter)
            .iter()
            .filter_map(|t| t.split_once(':').and_then(|(k, v)| condition(k, v)))
            .map(|sql| format!(" AND {sql}"))
            .collect();
        self.read(|c| {
            let now = now();
            let of_account = account.map_or(String::new(), |a| format!(" AND m.account_id = {a}")) + &narrow;
            let mut rows = Vec::new();
            match view {
                "starred" | "all" => conversations(
                    c,
                    &format!(
                        "SELECT {COLUMNS} FROM messages m WHERE {}{of_account}
                              AND m.folder_id NOT IN (SELECT id FROM folders WHERE role IN ('trash', 'spam')) ORDER BY m.id DESC",
                        if view == "starred" { "m.flagged = 1" } else { "1" }
                    ),
                    &[],
                    limit,
                    &mut rows,
                )?,
                "snoozed" => conversations(
                    c,
                    &format!("SELECT {COLUMNS} FROM messages m WHERE m.snoozed > 0 AND m.snoozed > ?1{of_account} ORDER BY m.snoozed"),
                    &[&now],
                    limit,
                    &mut rows,
                )?,
                tag if tag.starts_with("tag:") => {
                    let tagged = condition("tag", &tag["tag:".len()..]).ok_or_else(|| Error::new("Unknown tag"))?;
                    conversations(
                        c,
                        &format!(
                            "SELECT {COLUMNS} FROM messages m WHERE {tagged}{of_account}
                              AND m.folder_id NOT IN (SELECT id FROM folders WHERE role IN ('trash', 'spam')) ORDER BY m.id DESC"
                        ),
                        &[],
                        limit,
                        &mut rows,
                    )?
                }
                _ => {
                    let folders = match view.strip_prefix("folder:") {
                        Some(id) => vec![id.parse().map_err(|_| Error::new("Unknown folder"))?],
                        None => {
                            let roles: &[&str] = match view {
                                "inbox" | "unread" => &["inbox"],
                                "archive" => &["archive", "all"],
                                "sent" => &["sent"],
                                "drafts" => &["drafts"],
                                "trash" => &["trash"],
                                "spam" => &["spam"],
                                _ => return Err(Error::new("Unknown view")),
                            };
                            folder_ids(c, roles, account)?
                        }
                    };
                    let unread = if view == "unread" { " AND m.seen = 0" } else { "" };
                    for folder in folders {
                        conversations(
                            c,
                            &format!(
                                "SELECT {COLUMNS} FROM messages m WHERE m.folder_id = ?1 AND m.snoozed <= ?2{unread}{narrow} ORDER BY m.id DESC"
                            ),
                            &[&folder, &now],
                            limit,
                            &mut rows,
                        )?;
                    }
                    rows.sort_by_key(|r| std::cmp::Reverse(r.id));
                    if view == "inbox" {
                        let mut nudged = Vec::new();
                        conversations(
                            c,
                            &format!("SELECT {COLUMNS} FROM messages m WHERE m.nudge = 1{of_account} ORDER BY m.id DESC"),
                            &[],
                            limit,
                            &mut nudged,
                        )?;
                        rows.splice(0..0, nudged);
                    }
                }
            }
            finish(c, rows, limit)
        })
    }

    pub fn search(&self, query: &str, account: Option<i64>, limit: usize) -> Result<Vec<Row>> {
        let (text, mut filters) = parse_query(query);
        if let Some(a) = account {
            filters.push(format!("m.account_id = {a}"));
        }
        let filters = filters.join(" AND ");
        self.read(|c| {
            let mut rows = Vec::new();
            if text.is_empty() {
                conversations(c, &format!("SELECT {COLUMNS} FROM messages m WHERE {filters} ORDER BY m.id DESC"), &[], limit, &mut rows)?;
            } else {
                // Newest first comes straight out of the index, so a common word costs no more than a rare one.
                let sql = format!(
                    "SELECT {COLUMNS} FROM search CROSS JOIN messages m ON m.id = search.rowid
                     WHERE search MATCH ?1 AND {filters} ORDER BY search.rowid DESC"
                );
                conversations(c, &sql, &[&text], limit, &mut rows)?;
            }
            finish(c, rows, limit)
        })
    }

    /// The whole conversation that message `id` belongs to, oldest first, one copy of each message.
    pub fn thread(&self, id: i64) -> Result<Vec<Head>> {
        self.read(|c| {
            let mut s = c.prepare_cached(
                "SELECT m.id, m.account_id, m.from_name, m.from_addr, m.recipients, m.cc, m.date, m.subject, m.snippet,
                        m.message_id, m.seen = 0, m.flagged, m.attach, f.role, m.unsubscribe, m.auth,
                        (SELECT group_concat(tag, char(10)) FROM tagged t WHERE t.message_id = m.message_id)
                 FROM messages a JOIN messages m ON m.account_id = a.account_id AND m.thread = a.thread
                 JOIN folders f ON f.id = m.folder_id WHERE a.id = ?1
                 ORDER BY m.id = ?1 DESC, f.role = 'inbox' DESC, f.role = 'all'",
            )?;
            let all = s
                .query_map([id], |r| {
                    Ok(Head {
                        id: r.get(0)?,
                        account_id: r.get(1)?,
                        from_name: r.get(2)?,
                        from_addr: r.get(3)?,
                        recipients: r.get(4)?,
                        cc: r.get(5)?,
                        date: r.get(6)?,
                        subject: r.get(7)?,
                        snippet: r.get(8)?,
                        message_id: r.get(9)?,
                        unread: r.get(10)?,
                        flagged: r.get(11)?,
                        attach: r.get(12)?,
                        role: r.get(13)?,
                        unsubscribe: r.get(14)?,
                        auth: r.get(15)?,
                        tags: r.get::<_, Option<String>>(16)?.map_or_else(Vec::new, |t| t.lines().map(str::to_string).collect()),
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            // Deleted and junk messages show only when that is where the person is looking.
            let hidden = |role: &str| role == "trash" || role == "spam";
            let looking_at_hidden = all.first().is_some_and(|h| hidden(&h.role));
            let mut seen = HashSet::new();
            let mut out: Vec<Head> =
                all.into_iter().filter(|h| (looking_at_hidden || !hidden(&h.role)) && seen.insert(h.message_id.clone())).collect();
            out.sort_by_key(|h| (h.date, h.id));
            Ok(out)
        })
    }

    /// Applies `action` to the conversations of the messages `ids`, here at once and on the server soon.
    pub fn act(&self, ids: &[i64], action: &Action) -> Result<Undo> {
        self.apply(ids, action, true)
    }

    /// The same, to exactly the messages `ids`: what a rule matched, not the rest of the conversation.
    pub(crate) fn act_messages(&self, ids: &[i64], action: &Action) -> Result<Undo> {
        self.apply(ids, action, false)
    }

    fn apply(&self, ids: &[i64], action: &Action, whole: bool) -> Result<Undo> {
        let after = now() + UNDO_SECONDS;
        self.write(|c| {
            let mut undo = Undo::default();
            for &id in ids {
                let Some(rep) = by_id(c, id)? else { continue };
                let all = if whole { thread_of(c, id)? } else { vec![rep.clone()] };
                let targets: Vec<Msg> = match action {
                    Action::Read { on } => all.into_iter().filter(|m| m.seen != *on).collect(),
                    Action::Star { on: true } => vec![rep.clone()],
                    Action::Star { on: false } => all.into_iter().filter(|m| m.flagged).collect(),
                    Action::Archive => all.into_iter().filter(|m| m.role == "inbox").collect(),
                    Action::Inbox => all.into_iter().filter(|m| m.folder == rep.folder).collect(),
                    Action::Label { .. } => vec![rep.clone()],
                    // A tag belongs to the whole conversation, wherever its messages are.
                    Action::Tag { .. } | Action::Untag { .. } => all,
                    _ => all.into_iter().filter(|m| m.folder == rep.folder).collect(),
                };
                for m in targets {
                    let mut ops = Vec::new();
                    if let Action::Tag { tag } | Action::Untag { tag } = action {
                        let add = matches!(action, Action::Tag { .. });
                        let tag = super::tags::ensure(c, tag)?;
                        let sql = if add {
                            "INSERT OR IGNORE INTO tagged VALUES (?1, ?2)"
                        } else {
                            "DELETE FROM tagged WHERE message_id = ?1 AND tag = ?2"
                        };
                        if c.execute(sql, params![m.message_id, tag])? > 0 {
                            undo.tags.push((m.message_id.clone(), tag, add));
                        }
                        continue;
                    }
                    match action {
                        Action::Tag { .. } | Action::Untag { .. } => {}
                        Action::Read { on } => ops.extend(set_flag(c, &m, "seen", "\\Seen", *on, after)?),
                        Action::Star { on } => ops.extend(set_flag(c, &m, "flagged", "\\Flagged", *on, after)?),
                        Action::Snooze { until } => {
                            c.execute("UPDATE messages SET snoozed = ?2 WHERE id = ?1", params![m.id, until])?;
                        }
                        Action::Archive => {
                            let dest = role_folder(c, m.account, &["archive", "all"])?;
                            ops.extend(relocate(c, &m, (dest.0, &dest.1), after)?);
                            remember(c, &m, "archive", "")?;
                        }
                        Action::Inbox => {
                            let dest = role_folder(c, m.account, &["inbox"])?;
                            ops.extend(relocate(c, &m, (dest.0, &dest.1), after)?);
                        }
                        Action::Spam => {
                            let dest = role_folder(c, m.account, &["spam"])?;
                            ops.extend(relocate(c, &m, (dest.0, &dest.1), after)?);
                        }
                        Action::Trash if m.role != "trash" => {
                            let dest = role_folder(c, m.account, &["trash"])?;
                            ops.extend(relocate(c, &m, (dest.0, &dest.1), after)?);
                            remember(c, &m, "trash", "")?;
                        }
                        Action::Move { folder } => {
                            let name = folder_name(c, *folder, m.account)?;
                            ops.extend(relocate(c, &m, (*folder, &name), after)?);
                            remember(c, &m, "move", &name)?;
                        }
                        Action::Label { folder } => {
                            let dest = folder_name(c, *folder, m.account)?;
                            if let Some(uid) = m.uid {
                                ops.push(push(c, m.account, &Op::Copy { folder: m.folder_name.clone(), uid, dest }, after)?);
                            }
                        }
                        Action::Trash | Action::Delete => {
                            if !matches!(m.role.as_str(), "trash" | "spam") {
                                return Err(Error::new("Only messages in Trash or Spam can be deleted for good"));
                            }
                            if let Some(uid) = m.uid {
                                push(c, m.account, &Op::Delete { folder: m.folder_name.clone(), uid }, now())?;
                            }
                            c.execute("DELETE FROM messages WHERE id = ?1", [m.id])?;
                            continue;
                        }
                    }
                    undo.rows.push((m, ops));
                }
            }
            Ok(undo)
        })
    }

    pub fn undo(&self, undo: Undo) -> Result<()> {
        self.write(|c| {
            for (message_id, tag, added) in undo.tags.iter().rev() {
                let sql = if *added {
                    "DELETE FROM tagged WHERE message_id = ?1 AND tag = ?2"
                } else {
                    "INSERT OR IGNORE INTO tagged SELECT ?1, name FROM tags WHERE name = ?2"
                };
                c.execute(sql, params![message_id, tag])?;
            }
            // Last done, first taken back.
            for (before, ops) in undo.rows.into_iter().rev() {
                let mut cancelled = 0;
                for op in &ops {
                    cancelled += c.execute("DELETE FROM ops WHERE id = ?1", [op])?;
                }
                let current = match by_id(c, before.id)? {
                    Some(m) => Some(m),
                    // The server's own copy replaced the moved one.
                    None => c
                        .query_row(
                            &format!("{MSG} WHERE m.account_id = ?1 AND m.message_id = ?2 AND m.folder_id != ?3"),
                            params![before.account, before.message_id, before.folder],
                            msg,
                        )
                        .optional()?,
                };
                let Some(current) = current else { continue };
                if current.folder != before.folder {
                    if cancelled > 0 {
                        c.execute(
                            "UPDATE messages SET folder_id = ?2, uid = ?3 WHERE id = ?1",
                            params![current.id, before.folder, before.uid],
                        )?;
                    } else {
                        relocate(c, &current, (before.folder, &before.folder_name), now())?;
                    }
                } else if cancelled == 0 {
                    if current.seen != before.seen {
                        set_flag(c, &current, "seen", "\\Seen", before.seen, now())?;
                    }
                    if current.flagged != before.flagged {
                        set_flag(c, &current, "flagged", "\\Flagged", before.flagged, now())?;
                    }
                }
                c.execute(
                    "UPDATE messages SET seen = ?2, flagged = ?3, snoozed = ?4 WHERE id = ?1",
                    params![current.id, before.seen, before.flagged, before.snoozed],
                )?;
                c.execute("DELETE FROM history WHERE message_id = ?1 AND action != 'open'", [&before.message_id])?;
            }
            Ok(())
        })
    }

    /// Marks a conversation read because the person opened it.
    pub fn opened(&self, id: i64) -> Result<()> {
        self.write(|c| {
            c.execute("UPDATE messages SET nudge = 0 WHERE id = ?1", [id])?;
            for m in thread_of(c, id)?.into_iter().filter(|m| !m.seen) {
                set_flag(c, &m, "seen", "\\Seen", true, now())?;
                remember(c, &m, "open", "")?;
            }
            Ok(())
        })
    }

    /// After a folder is synced with nothing waiting, a moved message that never got a number is
    /// either a duplicate the server merged or a move it refused.
    pub fn drop_unsettled(&self, account: i64, folder: i64) -> Result<()> {
        self.write(|c| {
            let waiting: i64 = c.query_row("SELECT count(*) FROM ops WHERE account_id = ?1", [account], |r| r.get(0))?;
            if waiting == 0 {
                c.execute("DELETE FROM messages WHERE folder_id = ?1 AND uid IS NULL", [folder])?;
            }
            Ok(())
        })
    }

    /// Snoozed conversations whose time has come become unread again. Returns their ids.
    pub fn wake_snoozed(&self) -> Result<Vec<i64>> {
        let now = now();
        self.write(|c| {
            let ids: Vec<i64> = c
                .prepare_cached("SELECT id FROM messages WHERE snoozed > 0 AND snoozed <= ?1")?
                .query_map([now], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            for &id in &ids {
                if let Some(m) = by_id(c, id)? {
                    set_flag(c, &m, "seen", "\\Seen", false, now)?;
                }
                c.execute("UPDATE messages SET snoozed = 0 WHERE id = ?1", [id])?;
            }
            Ok(ids)
        })
    }

    /// "Remind me if nobody replies": flags the sent message once its time passes with no answer.
    pub fn check_reminders(&self) -> Result<Vec<i64>> {
        self.write(|c| {
            let due: Vec<(i64, i64, String)> = c
                .prepare_cached("SELECT id, account_id, message_id FROM reminders WHERE due <= ?1")?
                .query_map([now()], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect::<rusqlite::Result<_>>()?;
            let mut nudged = Vec::new();
            for (reminder, account, message_id) in due {
                let sent: Option<(i64, String, i64, String)> = c
                    .query_row(
                        "SELECT id, thread, date, from_addr FROM messages WHERE account_id = ?1 AND message_id = ?2",
                        params![account, message_id],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                    )
                    .optional()?;
                // Not synced back from the server yet: try again later.
                let Some((id, thread, date, me)) = sent else { continue };
                let replied: bool = c.query_row(
                    "SELECT EXISTS(SELECT 1 FROM messages WHERE account_id = ?1 AND thread = ?2 AND date >= ?3 AND lower(from_addr) != lower(?4))",
                    params![account, thread, date, me],
                    |r| r.get(0),
                )?;
                if !replied {
                    c.execute("UPDATE messages SET nudge = 1 WHERE id = ?1", [id])?;
                    nudged.push(id);
                }
                c.execute("DELETE FROM reminders WHERE id = ?1", [reminder])?;
            }
            Ok(nudged)
        })
    }

    /// Addresses written to or heard from that start like `text`, most used first.
    pub fn contacts(&self, text: &str) -> Result<Vec<(String, String)>> {
        let like = format!("{}%", text.to_lowercase().replace(['%', '_'], ""));
        self.read(|c| {
            let mut s = c.prepare_cached(
                "SELECT addr, name FROM contacts WHERE addr LIKE ?1 OR lower(name) LIKE ?1 OR lower(name) LIKE '% ' || ?1
                 ORDER BY weight DESC, seen DESC LIMIT 8",
            )?;
            Ok(s.query_map([like], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queries_are_quoted_so_that_punctuation_cannot_break_them() {
        let (text, filters) = parse_query(r#"from:bob@x.com "big news" is:unread has:attachment AND ) after:2026-01-02"#);
        assert_eq!(text, r#"sender : "bob@x.com"* "big news"* "AND"*"#);
        assert_eq!(filters.len(), 4);
        assert_eq!(filters[2], "m.date >= 1767312000");
        assert_eq!(parse_query("in:trash").1, ["m.folder_id IN (SELECT id FROM folders WHERE role = 'trash')"]);
    }
}
