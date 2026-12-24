//! The types shared by the database, the servers and the window.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Security {
    #[default]
    Tls,
    Starttls,
    /// No encryption: accepted only for a server on this computer.
    Plain,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Server {
    pub host: String,
    pub port: u16,
    pub security: Security,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Auth {
    #[default]
    Password,
    Microsoft,
    Google,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Account {
    pub id: i64,
    pub email: String,
    /// The name people see on sent mail.
    pub name: String,
    pub provider: String,
    pub color: String,
    pub signature: String,
    pub username: String,
    pub auth: Auth,
    pub imap: Server,
    pub smtp: Server,
    /// The provider files sent mail itself, so the app must not add a second copy.
    pub saves_sent: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Folder {
    pub id: i64,
    pub account_id: i64,
    /// The server's name for it.
    pub name: String,
    pub label: String,
    /// `inbox`, `sent`, `drafts`, `trash`, `spam`, `archive`, `all` or empty.
    pub role: String,
    pub unread: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Tag {
    pub name: String,
    pub color: String,
}

/// Who a message comes from, as far as its headers tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Person,
    List,
    /// A machine that takes no answers.
    Automated,
}

/// One conversation in a list.
#[derive(Debug, Clone, Serialize)]
pub struct Row {
    /// The newest message of the conversation in this view.
    pub id: i64,
    pub account_id: i64,
    pub thread: String,
    pub subject: String,
    pub from_name: String,
    pub from_addr: String,
    pub recipients: String,
    pub date: i64,
    pub snippet: String,
    pub count: i64,
    pub unread: bool,
    pub flagged: bool,
    pub attach: bool,
    pub answered: bool,
    /// Asked to be reminded and nobody replied.
    pub nudge: bool,
    pub kind: Kind,
    /// 0 can wait, 1 normal, 2 important.
    pub level: i64,
    pub tags: Vec<String>,
}

/// A message parsed from the server, ready to store.
#[derive(Debug, Clone, Default)]
pub struct Parsed {
    pub message_id: String,
    pub thread: String,
    pub subject: String,
    pub from_name: String,
    pub from_addr: String,
    pub recipients: String,
    pub cc: String,
    pub date: i64,
    pub size: i64,
    pub attach: bool,
    pub snippet: String,
    pub list_id: String,
    pub unsubscribe: String,
    pub auth: String,
    /// Plain text for the search index; empty when only the headers are known.
    pub text: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Flags {
    pub seen: bool,
    pub flagged: bool,
    pub answered: bool,
}

/// A change still to be made on the server.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Op {
    Flags { folder: String, uid: u32, flag: String, on: bool },
    Move { folder: String, uid: u32, dest: String },
    Copy { folder: String, uid: u32, dest: String },
    Delete { folder: String, uid: u32 },
}

impl Op {
    pub fn source(&self) -> (&str, u32) {
        match self {
            Op::Flags { folder, uid, .. } | Op::Move { folder, uid, .. } | Op::Copy { folder, uid, .. } | Op::Delete { folder, uid } => {
                (folder, *uid)
            }
        }
    }
}
