//! What matters in the inbox and why, worked out on this computer from the person's own habits.
//! No model and no network: points for and against, each with its reason in plain words.

use std::collections::{HashMap, HashSet};

use rusqlite::{OptionalExtension, params};
use serde::Serialize;

use crate::model::{Kind, Row};
use crate::store::Store;
use crate::{Result, now};

/// Parts of the name in an address that takes no answers.
pub(crate) const AUTOMATED: [&str; 10] =
    ["noreply", "no-reply", "no_reply", "donotreply", "do-not-reply", "notification", "mailer-daemon", "alerts", "automated", "bounce"];

pub(crate) fn kind(list: bool, addr: &str) -> Kind {
    let name = addr.rsplit_once('@').map_or(addr, |a| a.0).to_lowercase();
    match (list, AUTOMATED.iter().any(|word| name.contains(word))) {
        (true, _) => Kind::List,
        (_, true) => Kind::Automated,
        _ => Kind::Person,
    }
}

// ponytail: English only. Mail in other languages is still rated by who sent it and what the
// person does with it; add words per language if that isn't enough.
const PRESSING: &[&str] = &[
    "deadline",
    "urgent",
    "asap",
    "action required",
    "due date",
    "due on",
    "due by",
    "is due",
    "due today",
    "due tomorrow",
    "overdue",
    "past due",
    "final notice",
    "expires",
    "expiring",
    "by tomorrow",
    "by monday",
    "by tuesday",
    "by wednesday",
    "by thursday",
    "by friday",
    "end of day",
    "invoice",
    "payment",
    "contract",
    "signature",
    "interview",
    "appointment",
];
const REQUESTS: &[&str] = &[
    "could you",
    "can you",
    "would you",
    "will you",
    "please let me know",
    "let me know",
    "please send",
    "please confirm",
    "get back to me",
];
const BOILERPLATE: &[&str] = &[
    "unsubscribe",
    "view in browser",
    "view this email",
    "privacy policy",
    "all rights reserved",
    "copyright",
    "manage preferences",
    "email preferences",
    "do not reply",
    "hope this finds you",
    "hope you are well",
    "hope you re well",
    "sent from my",
    "confidential",
];

/// Lower case, with single spaces for everything that isn't a letter or digit, and one at each
/// end, so that a phrase is found only as whole words.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push(' ');
    for c in text.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            out.push(c);
        } else if !out.ends_with(' ') {
            out.push(' ');
        }
    }
    if !out.ends_with(' ') {
        out.push(' ');
    }
    out
}

fn mentions(plain: &str, phrases: &[&'static str]) -> Option<&'static str> {
    phrases.iter().find(|p| plain.contains(&format!(" {p} "))).copied()
}

/// What the sender wrote, without what they quoted and without their signature.
fn own_words(text: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    for line in text.lines() {
        let t = line.trim();
        let quote_follows = (t.starts_with("On ") && t.ends_with("wrote:")) || t.starts_with("-----Original Message");
        if quote_follows || line == "-- " || t == "--" || t.starts_with("Sent from my ") {
            break;
        }
        if !t.starts_with('>') {
            out.push(t);
        }
    }
    out.join("\n")
}

/// The one or two sentences that say the most, as they were written and in their order.
pub(crate) fn key_sentences(text: &str) -> String {
    const LONGEST: usize = 260;
    let own = own_words(text);
    let mut sentences: Vec<String> = Vec::new();
    for paragraph in own.split("\n\n") {
        let mut sentence = String::new();
        // Web addresses and tracking codes say nothing to a reader.
        for word in paragraph.split_whitespace().filter(|w| !w.contains("://") && w.chars().count() < 50) {
            if !sentence.is_empty() {
                sentence.push(' ');
            }
            sentence.push_str(word);
            if word.trim_end_matches(['"', ')', '”']).ends_with(['.', '?', '!']) && word.len() > 3 {
                sentences.push(std::mem::take(&mut sentence));
            }
        }
        sentences.push(sentence);
    }
    let greeting = |p: &str| ["hi", "hello", "dear", "hey", "good"].contains(&p.split_whitespace().next().unwrap_or_default());
    let mut scored: Vec<(i32, usize)> = Vec::new();
    for (at, sentence) in sentences.iter().enumerate() {
        let p = plain(sentence);
        let words = p.split_whitespace().count();
        if words < 3 || (words < 6 && greeting(&p)) || mentions(&p, BOILERPLATE).is_some() {
            continue;
        }
        let mut score = 0;
        score += 3 * i32::from(sentence.contains('?') || mentions(&p, REQUESTS).is_some());
        score += 3 * i32::from(mentions(&p, PRESSING).is_some());
        score += i32::from(p.chars().any(|c| c.is_ascii_digit()));
        score += 2 * i32::from(scored.is_empty());
        score -= i32::from(words < 5);
        scored.push((score, at));
        // What matters is near the top; a long newsletter isn't read to its end.
        if scored.len() == 60 {
            break;
        }
    }
    scored.sort_by_key(|&(score, at)| (-score, at));
    // The second one is only worth its room if it asks or presses.
    let mut best: Vec<usize> = scored.iter().take(2).enumerate().filter(|(n, s)| *n == 0 || s.0 >= 2).map(|(_, s)| s.1).collect();
    best.sort_unstable();
    let joined = best.iter().map(|&at| sentences[at].as_str()).collect::<Vec<_>>().join(" ");
    if joined.chars().count() <= LONGEST {
        return joined;
    }
    let cut: String = joined.chars().take(LONGEST).collect();
    format!("{}…", cut.rsplit_once(' ').map_or(cut.as_str(), |c| c.0))
}

/// Everything the rating looks at.
#[derive(Debug, Clone)]
struct Signals {
    kind: Kind,
    starred: bool,
    /// The person wrote in this conversation.
    part: bool,
    /// Conversations with this sender that the person wrote in.
    replied: i64,
    /// The sender's messages older than a day, and how many of them were read.
    total: i64,
    opened: i64,
    /// Deleted without reading.
    binned: i64,
    only_you: bool,
    to_you: bool,
    /// A sender check failed: it may not be from who it says.
    failed: bool,
    /// The person's own judgement of the sender.
    set: Option<bool>,
    /// Subject and first lines, through [`plain`].
    words: String,
    asks: bool,
}

/// The level (0 can wait, 1 normal, 2 important) and the reasons for it.
fn rate(s: &Signals) -> (i64, Vec<String>) {
    let mut reasons = Vec::new();
    let mut points = 0;
    let mut add = |n: i32, why: String| {
        points += n;
        reasons.push(why);
    };
    let list = s.kind == Kind::List;
    if s.failed {
        add(-4, "Failed the sender check".into());
    }
    if s.starred {
        add(3, "You starred it".into());
    }
    if s.part {
        add(3, "You took part in this conversation".into());
    } else if s.replied > 0 {
        add(2, "You have replied to this sender".into());
    }
    if s.kind == Kind::Person && s.asks {
        add(1, "Asks you something".into());
    }
    if let Some(word) = mentions(&s.words, PRESSING).filter(|_| !list) {
        add(1, format!("Mentions “{word}”"));
    }
    if s.kind == Kind::Person && s.only_you {
        add(1, "Sent only to you".into());
    }
    if list {
        add(-2, "Mailing list".into());
    } else if s.kind == Kind::Automated {
        add(-1, "Automated sender".into());
    }
    if s.binned >= 3 && s.binned * 2 >= s.total {
        add(-2, "You usually delete these unread".into());
    } else if s.total >= 5 && s.opened * 10 <= s.total {
        add(-2, "You rarely open these".into());
    } else if s.total >= 5 && s.opened * 5 >= s.total * 4 && !list {
        add(1, "You open nearly everything from them".into());
    }
    match s.set {
        Some(false) => (0, vec!["You marked this sender as never important".into()]),
        // Someone posing as an important sender must not profit from it.
        Some(true) if !s.failed => (2, vec!["You marked this sender as always important".into()]),
        _ if s.failed => (points.clamp(0, 1).into(), reasons),
        _ => (if points >= 3 { 2 } else { i64::from(points >= 0) }, reasons),
    }
}

fn address(recipient: &str) -> &str {
    recipient.rsplit_once('<').map_or(recipient, |r| r.1).trim_end_matches('>').trim()
}

/// One conversation in the inbox report.
#[derive(Debug, Clone, Serialize)]
pub struct Item {
    #[serde(flatten)]
    pub row: Row,
    pub reasons: Vec<String>,
    /// Its key sentences, or the start of it when the message isn't on this computer.
    pub summary: String,
    /// Asked something and not answered yet.
    pub waiting: bool,
    pub unsubscribe: bool,
}

/// How many messages a full refresh rates, and how many conversations a report lists.
// ponytail: newest first, so what is left out is old. Older inbox mail still gets its first rating from `rate_new`.
const REFRESH: usize = 5000;
const REPORTED: usize = 2000;
const READ_IN_FULL: usize = 60;

struct Unrated {
    id: i64,
    addr: String,
    signals: Signals,
    /// Whether the message was read for its questions before.
    asks: Option<bool>,
    readable: bool,
}

impl Store {
    /// Rates inbox messages that have none yet. Returns whether there were any.
    pub fn rate_new(&self) -> Result<bool> {
        let ids: Vec<i64> = self.read(|c| {
            let mut s = c.prepare_cached(
                "SELECT m.id FROM messages m JOIN folders f ON f.id = m.folder_id
                 WHERE f.role = 'inbox' AND m.has_raw = 1 AND m.id NOT IN (SELECT id FROM importance) ORDER BY m.id DESC LIMIT ?1",
            )?;
            Ok(s.query_map([REFRESH as i64], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
        })?;
        self.rate_messages(&ids)
    }

    /// Rates the newest inbox mail again: habits change, and so do stars and answers.
    pub fn rate_inbox(&self) -> Result<bool> {
        let mut ids = self.inbox_ids(None)?;
        ids.truncate(REFRESH);
        self.rate_messages(&ids)
    }

    /// Puts a sender's mail always or never first; `None` leaves it to the rating again.
    pub fn set_importance(&self, addr: &str, important: Option<bool>) -> Result<()> {
        let addr = addr.trim().to_lowercase();
        self.write(|c| {
            match important {
                Some(on) => c.execute("INSERT OR REPLACE INTO priority VALUES (?1, ?2)", params![addr, on])?,
                None => c.execute("DELETE FROM priority WHERE addr = ?1", [&addr])?,
            };
            Ok(())
        })?;
        let ids: Vec<i64> = self.read(|c| {
            let mut s = c.prepare_cached(
                "SELECT m.id FROM messages m JOIN folders f ON f.id = m.folder_id WHERE f.role = 'inbox' AND lower(m.from_addr) = ?1",
            )?;
            Ok(s.query_map([&addr], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
        })?;
        self.rate_messages(&ids).map(drop)
    }

    fn rate_messages(&self, ids: &[i64]) -> Result<bool> {
        if ids.is_empty() {
            return Ok(false);
        }
        let mine: HashMap<i64, String> = self.accounts()?.into_iter().map(|a| (a.id, a.email.to_lowercase())).collect();
        let mut found = self.read(|c| {
            let binned: HashMap<String, i64> = c
                .prepare_cached("SELECT from_addr, count(*) FROM history WHERE action = 'trash' AND unread GROUP BY from_addr")?
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            let set: HashMap<String, bool> = c
                .prepare_cached("SELECT addr, important FROM priority")?
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            // Conversations the person has written in.
            let own: HashSet<(i64, String)> = c
                .prepare_cached(
                    "SELECT DISTINCT m.account_id, m.thread FROM messages m JOIN folders f ON f.id = m.folder_id WHERE f.role = 'sent'",
                )?
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            let mut message = c.prepare_cached(
                "SELECT m.account_id, m.thread, m.from_addr, m.recipients, m.cc, m.subject, m.snippet, m.flagged, m.auth,
                        m.list_id != '' OR m.unsubscribe != '', m.has_raw = 1 AND m.size < 2000000, i.asks
                 FROM messages m LEFT JOIN importance i ON i.id = m.id WHERE m.id = ?1",
            )?;
            let mut sent_by =
                c.prepare_cached("SELECT account_id, thread, message_id, seen, date FROM messages WHERE lower(from_addr) = ?1")?;
            // (messages older than a day, of them read, conversations answered)
            let mut senders: HashMap<String, (i64, i64, i64)> = HashMap::new();
            let settled = now() - 86_400;
            let mut out = Vec::with_capacity(ids.len());
            for &id in ids {
                let row = message
                    .query_row([id], |r| {
                        let text = |n: usize| r.get::<_, String>(n);
                        Ok((
                            (r.get::<_, i64>(0)?, text(1)?),
                            (text(2)?.to_lowercase(), text(3)?.to_lowercase(), text(4)?.to_lowercase()),
                            format!("{} \n {}", text(5)?, text(6)?),
                            (r.get::<_, bool>(7)?, text(8)?, r.get::<_, bool>(9)?, r.get::<_, bool>(10)?, r.get::<_, Option<bool>>(11)?),
                        ))
                    })
                    .optional()?;
                let Some((conversation, (addr, to, cc), words, (starred, auth, list, readable, asks))) = row else { continue };
                let habits = match senders.get(&addr) {
                    Some(known) => *known,
                    None => {
                        let mut messages: HashMap<String, bool> = HashMap::new();
                        let mut answered: HashSet<(i64, String)> = HashSet::new();
                        let mut rows = sent_by.query([&addr])?;
                        while let Some(r) = rows.next()? {
                            let conversation = (r.get(0)?, r.get(1)?);
                            if own.contains(&conversation) {
                                answered.insert(conversation);
                            }
                            if r.get::<_, i64>(4)? < settled {
                                *messages.entry(r.get(2)?).or_default() |= r.get::<_, bool>(3)?;
                            }
                        }
                        let habits = (messages.len() as i64, messages.values().filter(|seen| **seen).count() as i64, answered.len() as i64);
                        senders.insert(addr.clone(), habits);
                        habits
                    }
                };
                let me = mine.get(&conversation.0).map_or("", String::as_str);
                let is_me = |line: &str| line.split(',').any(|r| address(r) == me);
                let signals = Signals {
                    kind: kind(list, &addr),
                    starred,
                    part: own.contains(&conversation),
                    total: habits.0,
                    opened: habits.1,
                    replied: habits.2,
                    binned: binned.get(&addr).copied().unwrap_or(0),
                    only_you: cc.is_empty() && !to.contains(',') && is_me(&to),
                    to_you: is_me(&to),
                    failed: auth.contains("=fail"),
                    set: set.get(&addr).copied(),
                    asks: false,
                    words: plain(&words),
                };
                out.push(Unrated { id, addr, signals, asks, readable });
            }
            Ok(out)
        })?;
        for m in &mut found {
            let s = &mut m.signals;
            // Only a person's message to the person themselves can be waiting for an answer.
            if s.kind != Kind::Person || !s.to_you || s.failed || mine.values().any(|me| *me == m.addr) {
                m.asks = Some(false);
            } else if m.asks.is_none()
                && m.readable
                && let Some(raw) = self.raw(m.id)?
            {
                let own = own_words(&crate::content::parse(&raw, 0, 0, true).text);
                m.asks = Some(
                    own.split_whitespace().any(|w| w.ends_with('?') && !w.contains("://")) || mentions(&plain(&own), REQUESTS).is_some(),
                );
            }
            s.asks = m.asks == Some(true);
        }
        let mut changed = 0;
        // In parts, so that a large inbox never holds up anything else that writes.
        for part in found.chunks(500) {
            changed += self.write(|c| {
                // The message may have gone since it was read.
                let mut s = c.prepare_cached(
                    "INSERT INTO importance SELECT id, ?2, ?3, ?4 FROM messages WHERE id = ?1
                     ON CONFLICT(id) DO UPDATE SET level = ?2, asks = ?3, reasons = ?4 WHERE level != ?2 OR asks IS NOT ?3 OR reasons != ?4",
                )?;
                let mut n = 0;
                for m in part {
                    let (level, reasons) = rate(&m.signals);
                    n += s.execute(params![m.id, level, m.asks, reasons.join("\n")])?;
                }
                Ok(n)
            })?;
        }
        Ok(changed > 0)
    }

    /// The inbox of the last `days`, conversation by conversation, with what each is about.
    pub fn report(&self, account: Option<i64>, days: Option<u32>) -> Result<Vec<Item>> {
        self.rate_inbox()?;
        let period = days.map_or(String::new(), |d| format!("newer:{d}d"));
        let waiting: HashSet<(i64, String)> = self
            .list("inbox", account, &format!("is:waiting {period}"), REPORTED)?
            .into_iter()
            .filter(|r| !r.nudge)
            .map(|r| (r.account_id, r.thread))
            .collect();
        // A sent message at the top of the inbox, asking to be followed up, isn't mail that came in.
        let rows: Vec<Row> = self.list("inbox", account, &period, REPORTED)?.into_iter().filter(|r| !r.nudge).collect();
        let mut out: Vec<Item> = self.read(|c| {
            let mut s = c.prepare_cached(
                "SELECT m.unsubscribe != '', coalesce(i.reasons, '') FROM messages m LEFT JOIN importance i ON i.id = m.id WHERE m.id = ?1",
            )?;
            let mut out = Vec::with_capacity(rows.len());
            for row in rows {
                let more: Option<(bool, String)> = s.query_row([row.id], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
                let Some((unsubscribe, reasons)) = more else { continue };
                out.push(Item {
                    waiting: waiting.contains(&(row.account_id, row.thread.clone())),
                    reasons: reasons.lines().map(str::to_string).collect(),
                    summary: row.snippet.clone(),
                    unsubscribe,
                    row,
                });
            }
            Ok(out)
        })?;
        let mut first: Vec<usize> = (0..out.len()).filter(|&i| out[i].row.level > 0 || out[i].waiting).collect();
        first.sort_by_key(|&i| (!out[i].waiting, -out[i].row.level));
        for i in first.into_iter().take(READ_IN_FULL) {
            if let Some(raw) = self.raw(out[i].row.id)? {
                let summary = key_sentences(&crate::content::parse(&raw, 0, 0, true).text);
                if !summary.is_empty() {
                    out[i].summary = summary;
                }
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Account, Flags};
    use crate::store::Action;

    fn stranger(words: &str) -> Signals {
        Signals {
            kind: Kind::Person,
            starred: false,
            part: false,
            replied: 0,
            total: 0,
            opened: 0,
            binned: 0,
            only_you: true,
            to_you: true,
            failed: false,
            set: None,
            words: plain(words),
            asks: false,
        }
    }

    #[test]
    fn what_counts_as_important() {
        let base = stranger("Lunch");
        let bank = stranger("URGENT: action required, verify your account");
        for (what, signals, level) in [
            ("a first message from someone", base.clone(), 1),
            ("someone the person writes with", Signals { replied: 2, ..base.clone() }, 2),
            ("a question with a deadline", Signals { asks: true, ..stranger("Can you sign by Friday") }, 2),
            ("a newsletter shouting", Signals { kind: Kind::List, only_you: false, ..bank.clone() }, 0),
            ("a machine's reminder", Signals { kind: Kind::Automated, ..stranger("Your payment is due") }, 1),
            ("mail that is always deleted", Signals { kind: Kind::Automated, total: 6, binned: 6, ..base.clone() }, 0),
            ("a phishing message", Signals { failed: true, asks: true, ..bank.clone() }, 0),
            ("someone posing as a friend", Signals { failed: true, part: true, replied: 9, starred: true, ..bank.clone() }, 1),
            ("someone posing as a chosen sender", Signals { failed: true, set: Some(true), ..bank }, 0),
            ("a chosen list", Signals { kind: Kind::List, set: Some(true), ..base.clone() }, 2),
            ("a friend turned down", Signals { part: true, set: Some(false), ..base }, 0),
        ] {
            assert_eq!(rate(&signals).0, level, "{what}: {:?}", rate(&signals));
        }
        assert_eq!(rate(&stranger("Due to rain")).1, ["Sent only to you"], "“due to” presses nobody");
    }

    #[test]
    fn kinds_of_sender() {
        assert_eq!(kind(false, "No-Reply@shop.test"), Kind::Automated);
        assert_eq!(kind(false, "ann@noreply-school.test"), Kind::Person);
        assert_eq!(kind(true, "ann@x.test"), Kind::List);
    }

    #[test]
    fn the_sentences_that_matter_are_picked() {
        let text = "Hi Sam,\n\nI hope this finds you well. We finished the first draft of the plan yesterday.\nIt covers the whole year. \
                    Could you check the budget by Friday?\n\nThanks,\nAnn\n-- \nAnn Hart, call me?\n\nOn Monday, Sam wrote:\n> Is it done?";
        assert_eq!(key_sentences(text), "We finished the first draft of the plan yesterday. Could you check the budget by Friday?");
        assert_eq!(key_sentences("Hello,\n\nhttps://x.test/aaa Unsubscribe here now.\n"), "");
        let long = key_sentences(&"word ".repeat(400));
        assert!(long.ends_with('…') && long.chars().count() <= 261, "{long}");
    }

    #[test]
    fn a_report_says_what_waits_until_it_is_answered() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = Store::open(&dir.path().join("mail.db"), &"d".repeat(64)).expect("open");
        let account = store.add_account(&Account { email: "Me@example.test".into(), ..Default::default() }).expect("account");
        let folder = |name: &str, role: &str| (name.to_string(), name.to_string(), role.to_string());
        let folders = store.set_folders(account, &[folder("INBOX", "inbox"), folder("Sent", "sent")]).expect("folders");
        let mail = |into: usize, uid: u32, from: &str, headers: &str, text: &str| {
            let raw = format!(
                "From: {from}\r\nTo: Me <me@example.test>\r\nSubject: s{uid}\r\nMessage-ID: <{uid}@x>\r\n{headers}Content-Type: text/plain\r\n\r\n{text}"
            );
            let p = crate::content::parse(raw.as_bytes(), 500, now() - 100 + i64::from(uid), true);
            store.insert(account, folders[into].0, &[(uid, p, Flags::default(), Some(raw.into_bytes()))]).expect("insert");
        };
        let long = "This is background and takes a while to read through. ".repeat(6);
        mail(0, 1, "Bob <bob@x.test>", "", &format!("{long}\n\nCould you come on Friday?"));
        mail(0, 2, "News <news@list.test>", "List-Id: <weekly.list.test>\r\n", "Did you see our offers?");
        mail(0, 3, "Pat <pat@x.test>", "", "Just so you know, the door is painted.");

        let report = store.report(None, Some(7)).expect("report");
        let of = |report: &[Item], subject: &str| report.iter().find(|i| i.row.subject == subject).expect("listed").clone();
        assert_eq!(report.len(), 3);
        assert!(of(&report, "s1").waiting && of(&report, "s1").summary.ends_with("Could you come on Friday?"), "{report:?}");
        assert!(!of(&report, "s2").waiting && !of(&report, "s3").waiting);
        assert_eq!(of(&report, "s2").row.level, 0);
        assert!(!store.rate_new().expect("rate"), "nothing is left without a rating");
        let listed = |filter: &str| store.list("inbox", None, filter, 10).expect("list").into_iter().map(|r| r.subject).collect::<Vec<_>>();
        assert_eq!(listed("is:waiting"), ["s1"]);
        assert_eq!(listed("is:low"), ["s2"]);
        assert_eq!(listed("is:list"), ["s2"]);
        assert_eq!(listed("is:people"), ["s3", "s1"]);
        assert_eq!(listed("from:BOB"), ["s1"]);
        assert_eq!(listed("newer:1d older:0d").len(), 3);
        assert!(listed("older:1d").is_empty() && listed("larger:1").is_empty() && listed("is:read").is_empty());
        assert_eq!(store.list("all", None, "is:unread", 10).expect("all").len(), 3);

        mail(1, 4, "Me <me@example.test>", "References: <1@x>\r\n", "Yes!");
        let report = store.report(None, None).expect("report");
        assert!(!of(&report, "s1").waiting, "answered");
        assert_eq!(of(&report, "s1").row.level, 2, "{:?}", of(&report, "s1").reasons);

        store.set_importance("News@list.test", Some(true)).expect("set");
        assert_eq!(listed("is:important"), ["s2", "s1"]);
        store.set_importance("news@list.test", None).expect("unset");
        assert_eq!(listed("is:important"), ["s1"]);
        let id = store.list("inbox", None, "from:pat", 1).expect("list")[0].id;
        store.act(&[id], &Action::Read { on: true }).expect("read");
        assert_eq!(listed("is:read"), ["s3"]);
    }
}
