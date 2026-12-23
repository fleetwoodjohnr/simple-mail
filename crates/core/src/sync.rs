//! Speaking IMAP: folders, new and vanished messages, flags, and pushing the person's changes.

use std::collections::HashSet;

use async_imap::types::{Flag, NameAttribute};
use futures::TryStreamExt;

use crate::content;
use crate::model::{Account, Auth, Flags, Op};
use crate::net::{self, Stream};
use crate::store::Store;
use crate::{Error, Result};

/// A password, or an OAuth access token.
pub struct Secret(pub String);

pub struct Session {
    pub imap: async_imap::Session<Stream>,
    condstore: bool,
    can_move: bool,
    uidplus: bool,
    pub idle: bool,
    selected: Option<String>,
}

struct XOauth2 {
    reply: Option<String>,
}

impl async_imap::Authenticator for XOauth2 {
    type Response = String;
    fn process(&mut self, _: &[u8]) -> String {
        // A second challenge carries the error; an empty answer lets the server report it.
        self.reply.take().unwrap_or_default()
    }
}

/// What the server said, without the library's wrapping around it.
fn server_words(reason: &str) -> &str {
    reason.split_once("info: Some(\"").and_then(|(_, r)| r.rsplit_once("\")")).map_or(reason, |(words, _)| words)
}

/// A refused sign-in in words a person can act on: the libraries wrap the server's answer in their
/// own notation.
pub(crate) fn refusal(host: &str, reason: &str) -> Error {
    let words = server_words(reason);
    let says = |any: &[&str]| any.iter().any(|m| words.contains(m));
    if says(&["Application-specific password required"]) {
        Error::new(format!("{host} needs an app password, not your normal password"))
    } else if says(&["AUTHENTICATIONFAILED", "Invalid credentials", "(535)", "LOGIN failed"]) {
        Error::new(format!("{host} didn't accept that email address and password"))
    } else {
        Error::new(format!("Sign-in was refused by {host}: {words}"))
    }
}

pub async fn login(account: &Account, secret: &Secret, pin: &mut Option<Vec<u8>>) -> Result<Session> {
    let stream = net::connect(&account.imap, pin).await?;
    let mut client = async_imap::Client::new(stream);
    if account.imap.security != crate::model::Security::Starttls {
        client.read_response().await?.ok_or_else(|| Error::new("The server closed the connection"))?;
    }
    let refused = |e: async_imap::error::Error| refusal(&account.imap.host, &e.to_string());
    let mut imap = match account.auth {
        Auth::Password => client.login(&account.username, &secret.0).await.map_err(|(e, _)| refused(e))?,
        Auth::Microsoft | Auth::Google => {
            let reply = format!("user={}\x01auth=Bearer {}\x01\x01", account.username, secret.0);
            client.authenticate("XOAUTH2", XOauth2 { reply: Some(reply) }).await.map_err(|(e, _)| refused(e))?
        }
    };
    let caps = imap.capabilities().await?;
    Ok(Session {
        condstore: caps.has_str("CONDSTORE"),
        can_move: caps.has_str("MOVE"),
        uidplus: caps.has_str("UIDPLUS"),
        idle: caps.has_str("IDLE"),
        imap,
        selected: None,
    })
}

/// IMAP's own encoding of non-ASCII folder names.
pub fn decode_utf7(name: &str) -> String {
    use base64::Engine as _;
    let mut out = String::new();
    let mut rest = name;
    while let Some(start) = rest.find('&') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(end) = after.find('-') else {
            out.push_str(&rest[start..]);
            return out;
        };
        let coded = &after[..end];
        if coded.is_empty() {
            out.push('&');
        } else {
            match base64::engine::general_purpose::STANDARD_NO_PAD.decode(coded.replace(',', "/")) {
                Ok(bytes) => {
                    let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|&p| u16::from_be_bytes(p)).collect();
                    out.push_str(&String::from_utf16_lossy(&units));
                }
                Err(_) => out.push_str(&rest[start..start + end + 2]),
            }
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

fn role(name: &str, label: &str, attributes: &[NameAttribute]) -> &'static str {
    if name.eq_ignore_ascii_case("INBOX") {
        return "inbox";
    }
    for a in attributes {
        match a {
            NameAttribute::Sent => return "sent",
            NameAttribute::Drafts => return "drafts",
            NameAttribute::Trash => return "trash",
            NameAttribute::Junk => return "spam",
            NameAttribute::Archive => return "archive",
            NameAttribute::All => return "all",
            _ => {}
        }
    }
    // Servers without the special-use extension: go by the usual names.
    match label.to_ascii_lowercase().as_str() {
        "sent" | "sent items" | "sent messages" => "sent",
        "drafts" => "drafts",
        "trash" | "deleted items" | "deleted messages" => "trash",
        "spam" | "junk" | "junk email" | "bulk mail" => "spam",
        "archive" | "archives" => "archive",
        _ => "",
    }
}

/// The account's folders as (server name, shown name, role), one folder per role. Creates an
/// Archive folder if there is nowhere to archive to.
pub async fn folders(session: &mut Session) -> Result<Vec<(String, String, String)>> {
    let mut names: Vec<_> = session.imap.list(Some(""), Some("*")).await?.try_collect().await?;
    let archives = |attributes: &[NameAttribute], name: &str| matches!(role(name, &decode_utf7(name), attributes), "archive" | "all");
    if !names.iter().any(|n| archives(n.attributes(), n.name())) {
        // Refused on some servers; then Archive just reports that there is no such folder.
        if session.imap.create("Archive").await.is_ok() {
            names = session.imap.list(Some(""), Some("*")).await?.try_collect().await?;
        }
    }
    let mut out = Vec::new();
    let mut taken = HashSet::new();
    for n in &names {
        if n.attributes().iter().any(|a| {
            matches!(a, NameAttribute::NoSelect) || matches!(a, NameAttribute::Extension(e) if e.eq_ignore_ascii_case("\\NonExistent"))
        }) {
            continue;
        }
        let mut label = decode_utf7(n.name());
        if let Some(d) = n.delimiter() {
            label = label.strip_prefix("[Gmail]").and_then(|l| l.strip_prefix(d)).map_or_else(|| label.clone(), str::to_string);
            label = label.replace(d, " / ");
        }
        // Gmail's "Important" and "Starred" repeat mail that is already elsewhere.
        if n.name().starts_with("[Gmail]") && (label == "Important" || label == "Starred") {
            continue;
        }
        let mut r = role(n.name(), &label, n.attributes());
        if !r.is_empty() && !taken.insert(r) {
            r = "";
        }
        if r == "inbox" {
            label = "Inbox".into();
        }
        out.push((n.name().to_string(), label, r.to_string()));
    }
    Ok(out)
}

/// The other way: a typed name as the server stores it.
fn encode_utf7(name: &str) -> String {
    use base64::Engine as _;
    let mut out = String::new();
    let mut run: Vec<u8> = Vec::new();
    // The space at the end flushes whatever non-ASCII run is still open, and is dropped again.
    for c in name.chars().chain([' ']) {
        if !matches!(c, ' '..='~') {
            run.extend(c.encode_utf16(&mut [0; 2]).iter().flat_map(|u| u.to_be_bytes()));
            continue;
        }
        if !run.is_empty() {
            let coded = base64::engine::general_purpose::STANDARD_NO_PAD.encode(&run).replace('/', ",");
            out.push_str(&format!("&{coded}-"));
            run.clear();
        }
        out.push(c);
        if c == '&' {
            out.push('-');
        }
    }
    out.pop();
    out
}

/// A typed folder name as this server spells it. A "/" nests it, whatever the server separates
/// levels with.
async fn server_name(session: &mut Session, typed: &str) -> Result<String> {
    let parts: Vec<&str> = typed.split('/').map(str::trim).filter(|p| !p.is_empty()).collect();
    if parts.is_empty() || typed.chars().any(char::is_control) {
        return Err(Error::new("Type a folder name"));
    }
    let names: Vec<_> = session.imap.list(Some(""), Some("*")).await?.try_collect().await?;
    let separator = names.iter().find_map(|n| n.delimiter()).unwrap_or("/");
    Ok(encode_utf7(&parts.join(separator)))
}

fn folder_refused(what: &str, e: async_imap::error::Error) -> Error {
    Error::new(format!("The server didn't {what} the folder: {}", server_words(&e.to_string())))
}

pub async fn create_folder(session: &mut Session, typed: &str) -> Result<()> {
    let full = server_name(session, typed).await?;
    session.imap.create(&full).await.map_err(|e| folder_refused("create", e))?;
    // Some other mail apps only show subscribed folders.
    let _ = session.imap.subscribe(&full).await;
    Ok(())
}

/// Renames a folder; the server takes what is inside it along. Returns the new server name.
pub async fn rename_folder(session: &mut Session, old: &str, typed: &str) -> Result<String> {
    let new = server_name(session, typed).await?;
    if new != old {
        // Some servers refuse to rename the folder that is open.
        select(session, "INBOX").await?;
        session.imap.rename(old, &new).await.map_err(|e| folder_refused("rename", e))?;
        let _ = session.imap.subscribe(&new).await;
    }
    Ok(new)
}

/// Deletes `folders`, deepest first. With `trash`, their mail is moved there first. Gmail's
/// folders are labels, so there the mail stays in All Mail without that.
pub async fn delete_folders(session: &mut Session, folders: &[String], trash: Option<&str>) -> Result<()> {
    for name in folders {
        if let Some(trash) = trash {
            let mail = session.imap.select(name).await?.exists;
            session.selected = Some(name.clone());
            // Every message on the server, downloaded here or not.
            if mail > 0 && session.can_move {
                session.imap.uid_mv("1:*", trash).await?;
            } else if mail > 0 {
                session.imap.uid_copy("1:*", trash).await?;
            }
        }
        select(session, "INBOX").await?;
        session.imap.delete(name).await.map_err(|e| folder_refused("delete", e))?;
    }
    Ok(())
}

/// `1:3,7,9:10` for a list of uids.
pub fn uid_set(uids: &[u32]) -> String {
    let mut sorted = uids.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    let mut ranges: Vec<(u32, u32)> = Vec::new();
    for uid in sorted {
        match ranges.last_mut() {
            Some(last) if last.1 + 1 == uid => last.1 = uid,
            _ => ranges.push((uid, uid)),
        }
    }
    ranges.iter().map(|(a, b)| if a == b { a.to_string() } else { format!("{a}:{b}") }).collect::<Vec<_>>().join(",")
}

fn flags_of<'a>(flags: impl Iterator<Item = Flag<'a>>) -> Flags {
    let mut out = Flags::default();
    for f in flags {
        match f {
            Flag::Seen => out.seen = true,
            Flag::Flagged => out.flagged = true,
            Flag::Answered => out.answered = true,
            _ => {}
        }
    }
    out
}

/// What a folder sync found.
#[derive(Default)]
pub struct Synced {
    /// Ids of messages that arrived since the last sync (never during the first).
    pub arrived: Vec<i64>,
    pub changed: bool,
}

pub async fn sync_folder(
    session: &mut Session,
    store: &Store,
    account: i64,
    folder: i64,
    name: &str,
    progress: &(dyn Fn() + Send + Sync),
) -> Result<Synced> {
    let mailbox = if session.condstore { session.imap.select_condstore(name).await? } else { session.imap.select(name).await? };
    session.selected = Some(name.to_string());
    let validity = mailbox.uid_validity.unwrap_or(0);
    let (old_validity, old_modseq, synced) = store.folder_state(folder)?;
    let mut out = Synced::default();
    if old_validity != 0 && old_validity != validity {
        store.clear_folder(folder)?;
        out.changed = true;
    }
    let first = !synced || (old_validity != 0 && old_validity != validity);

    let server: HashSet<u32> = if mailbox.exists == 0 { HashSet::new() } else { session.imap.uid_search("ALL").await? };
    let local: HashSet<u32> = store.uids(folder)?.into_iter().collect();
    let pending = store.pending_uids(account, name)?;

    let gone: Vec<u32> = local.difference(&server).copied().collect();
    if !gone.is_empty() {
        store.remove_uids(folder, &gone)?;
        out.changed = true;
    }

    // Flags first, for what is already here: only what changed, when the server can say so.
    if !local.is_empty() && !server.is_empty() {
        let (set, items) = if session.condstore && old_modseq > 0 && !first {
            ("1:*".to_string(), format!("(UID FLAGS) (CHANGEDSINCE {old_modseq})"))
        } else {
            // ponytail: without CONDSTORE only the newest 2000 are checked for changes made elsewhere.
            let mut newest: Vec<u32> = local.iter().copied().collect();
            newest.sort_unstable_by(|a, b| b.cmp(a));
            newest.truncate(2000);
            (format!("{}:*", newest.last().copied().unwrap_or(1)), "(UID FLAGS)".to_string())
        };
        let found: Vec<_> = session.imap.uid_fetch(set, items).await?.try_collect().await?;
        let flags: Vec<(u32, Flags)> = found.iter().filter_map(|f| Some((f.uid?, flags_of(f.flags())))).collect();
        out.changed |= store.set_server_flags(folder, &flags, &pending)?;
    }

    let mut missing: Vec<u32> = server.iter().copied().filter(|u| !local.contains(u) && !pending.contains(u)).collect();
    missing.sort_unstable_by(|a, b| b.cmp(a));
    for chunk in missing.chunks(500) {
        let found: Vec<_> =
            session.imap.uid_fetch(uid_set(chunk), "(UID FLAGS RFC822.SIZE INTERNALDATE BODY.PEEK[HEADER])").await?.try_collect().await?;
        let batch: Vec<_> = found
            .iter()
            .filter_map(|f| {
                let uid = f.uid?;
                let header = f.header()?;
                let received = f.internal_date().map_or_else(crate::now, |d| d.timestamp());
                let parsed = content::parse(header, i64::from(f.size.unwrap_or(0)), received, false);
                Some((uid, parsed, flags_of(f.flags()), None))
            })
            .collect();
        let new = store.insert(account, folder, &batch)?;
        out.changed |= !batch.is_empty();
        if !first {
            out.arrived.extend(new);
        }
        progress();
    }
    store.set_folder_state(folder, validity, mailbox.highest_modseq.unwrap_or(0), true)?;
    store.drop_unsettled(account, folder)?;
    Ok(out)
}

async fn select(session: &mut Session, name: &str) -> Result<()> {
    if session.selected.as_deref() != Some(name) {
        session.imap.select(name).await?;
        session.selected = Some(name.to_string());
    }
    Ok(())
}

/// Downloads whole messages by (local id, uid). Returns how many arrived.
pub async fn fetch_bodies(session: &mut Session, store: &Store, folder: &str, wanted: &[(i64, u32)]) -> Result<usize> {
    if wanted.is_empty() {
        return Ok(0);
    }
    select(session, folder).await?;
    let uids: Vec<u32> = wanted.iter().map(|w| w.1).collect();
    let found: Vec<_> = session.imap.uid_fetch(uid_set(&uids), "(UID BODY.PEEK[])").await?.try_collect().await?;
    let mut n = 0;
    for f in &found {
        let (Some(uid), Some(raw)) = (f.uid, f.body()) else { continue };
        let Some(&(id, _)) = wanted.iter().find(|w| w.1 == uid) else { continue };
        let parsed = content::parse(raw, raw.len() as i64, crate::now(), true);
        store.set_raw(id, raw, &parsed)?;
        n += 1;
    }
    Ok(n)
}

async fn mark_deleted(session: &mut Session, uid: u32) -> Result<()> {
    let _: Vec<_> = session.imap.uid_store(uid.to_string(), "+FLAGS.SILENT (\\Deleted)").await?.try_collect().await?;
    if session.uidplus {
        let _: Vec<_> = session.imap.uid_expunge(uid.to_string()).await?.try_collect().await?;
    } else {
        let _: Vec<_> = session.imap.expunge().await?.try_collect().await?;
    }
    Ok(())
}

pub async fn push_op(session: &mut Session, op: &Op) -> Result<()> {
    let (folder, uid) = op.source();
    select(session, folder).await?;
    match op {
        Op::Flags { flag, on, .. } => {
            let sign = if *on { '+' } else { '-' };
            let _: Vec<_> = session.imap.uid_store(uid.to_string(), format!("{sign}FLAGS.SILENT ({flag})")).await?.try_collect().await?;
        }
        Op::Move { dest, .. } if session.can_move => session.imap.uid_mv(uid.to_string(), dest).await?,
        Op::Move { dest, .. } => {
            session.imap.uid_copy(uid.to_string(), dest).await?;
            mark_deleted(session, uid).await?;
        }
        Op::Copy { dest, .. } => session.imap.uid_copy(uid.to_string(), dest).await?,
        Op::Delete { .. } => mark_deleted(session, uid).await?,
    }
    Ok(())
}

pub async fn append(session: &mut Session, folder: &str, raw: &[u8]) -> Result<()> {
    session.imap.append(folder, Some("(\\Seen)"), None, raw).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uid_sets_folder_names_and_roles() {
        assert_eq!(uid_set(&[9, 1, 2, 3, 7, 10, 2]), "1:3,7,9:10");
        assert_eq!(decode_utf7("Entw&APw-rfe &- Co"), "Entwürfe & Co");
        assert_eq!(decode_utf7("broken &xyz"), "broken &xyz");
        assert_eq!(encode_utf7("Entwürfe & Co"), "Entw&APw-rfe &- Co");
        assert_eq!(decode_utf7(&encode_utf7("Ünï 📁 ~end é")), "Ünï 📁 ~end é");
        assert_eq!(role("INBOX", "Inbox", &[]), "inbox");
        assert_eq!(role("[Gmail]/Bin", "Bin", &[NameAttribute::Trash]), "trash");
        assert_eq!(role("Sent Items", "Sent Items", &[]), "sent");
    }
}

#[cfg(test)]
mod refusal_tests {
    use super::refusal;

    #[test]
    fn a_refused_sign_in_is_explained() {
        let gmail = "no response: code: None, info: Some(\"[AUTHENTICATIONFAILED] Invalid credentials (Failure)\")";
        assert_eq!(refusal("imap.gmail.com", gmail).0, "imap.gmail.com didn't accept that email address and password");
        let normal = "no response: code: None, info: Some(\"[ALERT] Application-specific password required\")";
        assert!(refusal("imap.gmail.com", normal).0.contains("needs an app password"));
        let other = "no response: code: None, info: Some(\"IMAP access is disabled\")";
        assert_eq!(refusal("x.example", other).0, "Sign-in was refused by x.example: IMAP access is disabled");
    }
}
