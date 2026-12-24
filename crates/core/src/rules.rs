//! Automatic handling of new mail, and suggestions for it drawn from what the person does.

use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::store::{Action, Store, Undo};
use crate::{Result, now};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Field {
    From,
    To,
    Subject,
    Body,
    List,
    Attachment,
    /// Kilobytes.
    Size,
    /// Days since it was sent.
    Age,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Test {
    Contains,
    Lacks,
    Is,
    Ends,
    Over,
    Under,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Condition {
    pub field: Field,
    pub test: Test,
    #[serde(default)]
    pub value: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Do {
    Move {
        folder: String,
    },
    Label {
        folder: String,
    },
    Tag {
        tag: String,
    },
    Archive,
    Trash,
    Read,
    Star,
    /// No notification.
    Silence,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Rule {
    pub id: i64,
    pub name: String,
    pub enabled: bool,
    /// Only this account, or every account.
    pub account_id: Option<i64>,
    /// All conditions must hold, or any one of them.
    pub all: bool,
    pub conditions: Vec<Condition>,
    pub actions: Vec<Do>,
}

impl Default for Rule {
    fn default() -> Self {
        Rule { id: 0, name: String::new(), enabled: true, account_id: None, all: true, conditions: vec![], actions: vec![] }
    }
}

#[derive(Default)]
pub(crate) struct Facts {
    pub id: i64,
    pub account: i64,
    pub from: String,
    pub from_name: String,
    pub from_addr: String,
    pub to: String,
    pub subject: String,
    pub body: String,
    pub list: String,
    /// A mailing list, by its List-Id or its offer to unsubscribe.
    pub bulk: bool,
    pub attach: bool,
    pub size: i64,
    pub date: i64,
    pub seen: bool,
}

fn holds(c: &Condition, f: &Facts, now: i64) -> bool {
    let number = || c.value.trim().parse::<i64>().ok();
    let text = match c.field {
        // "is" compares the address alone; the others also look at the name.
        Field::From if c.test == Test::Is || c.test == Test::Ends => &f.from_addr,
        Field::From => &f.from,
        Field::To => &f.to,
        Field::Subject => &f.subject,
        Field::Body => &f.body,
        // Without a value: any mailing list, or none.
        Field::List if c.value.trim().is_empty() => return f.bulk != (c.test == Test::Lacks),
        Field::List => &f.list,
        Field::Attachment => return f.attach != (c.test == Test::Lacks),
        Field::Size | Field::Age => {
            let Some(limit) = number() else { return false };
            let have = if c.field == Field::Size { f.size / 1024 } else { (now - f.date) / 86_400 };
            return match c.test {
                Test::Over => have > limit,
                Test::Under => have < limit,
                _ => have == limit,
            };
        }
    };
    let (text, want) = (text.to_lowercase(), c.value.trim().to_lowercase());
    // An empty value would match everything.
    if want.is_empty() {
        return false;
    }
    match c.test {
        Test::Contains => text.contains(&want),
        Test::Lacks => !text.contains(&want),
        Test::Is => text == want,
        Test::Ends => text.ends_with(&want),
        Test::Over | Test::Under => false,
    }
}

pub(crate) fn matches(rule: &Rule, f: &Facts, now: i64) -> bool {
    !rule.conditions.is_empty()
        && rule.account_id.is_none_or(|a| a == f.account)
        && if rule.all { rule.conditions.iter().all(|c| holds(c, f, now)) } else { rule.conditions.iter().any(|c| holds(c, f, now)) }
}

/// What a run over several rules did, or would do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Ran {
    /// Messages that at least one rule matched.
    pub total: usize,
    /// How many each rule matched, by rule id.
    pub rules: Vec<(i64, usize)>,
}

/// Leaves the inbox, or would.
pub(crate) fn moves(action: &Do) -> bool {
    matches!(action, Do::Move { .. } | Do::Archive | Do::Trash)
}

impl Store {
    pub fn rules(&self) -> Result<Vec<Rule>> {
        self.read(|c| {
            let mut out = Vec::new();
            let mut s = c.prepare_cached("SELECT id, data FROM rules ORDER BY id")?;
            for row in s.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))? {
                let (id, data) = row?;
                let mut rule: Rule = serde_json::from_str(&data)?;
                rule.id = id;
                out.push(rule);
            }
            Ok(out)
        })
    }

    pub fn save_rule(&self, rule: &Rule) -> Result<i64> {
        if rule.conditions.is_empty() || rule.actions.is_empty() {
            return Err(crate::Error::new("A rule needs at least one condition and one action"));
        }
        if rule.conditions.iter().any(|c| !matches!(c.field, Field::Attachment | Field::List) && c.value.trim().is_empty()) {
            return Err(crate::Error::new("Fill in every condition"));
        }
        self.write(|c| {
            let data = serde_json::to_string(rule)?;
            if rule.id == 0 {
                c.execute("INSERT INTO rules(data) VALUES (?1)", [data])?;
                Ok(c.last_insert_rowid())
            } else {
                c.execute("UPDATE rules SET data = ?2 WHERE id = ?1", params![rule.id, data])?;
                Ok(rule.id)
            }
        })
    }

    pub fn delete_rule(&self, id: i64) -> Result<()> {
        self.write(|c| {
            c.execute("DELETE FROM rules WHERE id = ?1", [id])?;
            Ok(())
        })
    }

    /// What rules look at, for each of `ids` that still exists.
    pub(crate) fn facts(&self, ids: &[i64], body: bool) -> Result<Vec<Facts>> {
        let mut found = self.read(|c| {
            let mut s = c.prepare_cached(
                "SELECT account_id, from_name, from_addr, recipients || ' ' || cc, subject, list_id, attach, size, date,
                        list_id != '' OR unsubscribe != '', seen FROM messages WHERE id = ?1",
            )?;
            let mut out = Vec::with_capacity(ids.len());
            for &id in ids {
                let facts = s.query_row([id], |r| {
                    let (name, address): (String, String) = (r.get(1)?, r.get(2)?);
                    Ok(Facts {
                        id,
                        account: r.get(0)?,
                        from: format!("{name} {address}"),
                        from_name: name,
                        from_addr: address,
                        to: r.get(3)?,
                        subject: r.get(4)?,
                        body: String::new(),
                        list: r.get(5)?,
                        attach: r.get(6)?,
                        size: r.get(7)?,
                        date: r.get(8)?,
                        bulk: r.get(9)?,
                        seen: r.get(10)?,
                    })
                });
                out.extend(facts.optional()?);
            }
            Ok(out)
        })?;
        if body {
            for f in &mut found {
                if let Some(raw) = self.raw(f.id)? {
                    f.body = crate::content::parse(&raw, 0, 0, true).text;
                }
            }
        }
        Ok(found)
    }

    /// Which of `ids` each rule applies to. Every message is read once, however many rules there are.
    fn matching_each(&self, rules: &[Rule], ids: &[i64]) -> Result<Vec<Vec<i64>>> {
        let body = rules.iter().any(|r| r.conditions.iter().any(|c| c.field == Field::Body));
        let now = now();
        let mut out = vec![Vec::new(); rules.len()];
        // In parts, so that the texts of a whole inbox are never in memory together.
        for part in ids.chunks(500) {
            for f in self.facts(part, body)? {
                for (rule, matched) in rules.iter().zip(&mut out) {
                    if matches(rule, &f, now) {
                        matched.push(f.id);
                    }
                }
            }
        }
        Ok(out)
    }

    /// Which of `ids` the rule applies to.
    pub fn matching(&self, rule: &Rule, ids: &[i64]) -> Result<Vec<i64>> {
        Ok(self.matching_each(std::slice::from_ref(rule), ids)?.remove(0))
    }

    /// Everything in the inboxes, or in one account's, newest first.
    pub fn inbox_ids(&self, account: Option<i64>) -> Result<Vec<i64>> {
        self.read(|c| {
            let mut s = c.prepare_cached(
                "SELECT m.id FROM messages m JOIN folders f ON f.id = m.folder_id
                 WHERE f.role = 'inbox' AND (?1 IS NULL OR m.account_id = ?1) ORDER BY m.id DESC",
            )?;
            Ok(s.query_map([account], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
        })
    }

    /// Runs several rules over `ids` as one thing to undo; with `dry`, only says what they match.
    pub fn run_rules(&self, rules: &[Rule], ids: &[i64], dry: bool) -> Result<(Ran, Undo)> {
        let matched = self.matching_each(rules, ids)?;
        let mut undo = Undo::default();
        // All marking and tagging first: a message that one rule has moved can't be marked on the
        // server by the next.
        for moving in [false, true] {
            for (rule, ids) in rules.iter().zip(&matched).filter(|_| !dry) {
                let actions: Vec<Do> = rule.actions.iter().filter(|a| moves(a) == moving).cloned().collect();
                if !actions.is_empty() {
                    undo.and(self.run_rule(&Rule { actions, ..rule.clone() }, ids)?);
                }
            }
        }
        let total = matched.iter().flatten().collect::<std::collections::HashSet<_>>().len();
        Ok((Ran { total, rules: rules.iter().zip(&matched).map(|(r, ids)| (r.id, ids.len())).collect() }, undo))
    }

    /// Carries out a rule's actions on messages it matched.
    pub fn run_rule(&self, rule: &Rule, ids: &[i64]) -> Result<Undo> {
        let mut undo = Undo::default();
        // Moving comes last: a message that has moved can't be marked or labelled on the server yet.
        let mut actions = rule.actions.clone();
        actions.sort_by_key(moves);
        for &id in ids {
            let Some((account, message_id)) = self.read(|c| {
                Ok(c.query_row("SELECT account_id, message_id FROM messages WHERE id = ?1", [id], |r| {
                    Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
                })
                .optional()?)
            })?
            else {
                continue;
            };
            let folder = |name: &str| -> Result<Option<i64>> {
                self.read(|c| {
                    // A rule may hold the server's name or the shown one ("Work.Clients" or "Work / Clients").
                    Ok(c.query_row(
                        "SELECT id FROM folders WHERE account_id = ?1 AND (name = ?2 OR label = ?2) ORDER BY name = ?2 DESC LIMIT 1",
                        params![account, name],
                        |r| r.get(0),
                    )
                    .optional()?)
                })
            };
            for action in &actions {
                let action = match action {
                    Do::Move { folder: f } => folder(f)?.map(|folder| Action::Move { folder }),
                    Do::Label { folder: f } => folder(f)?.map(|folder| Action::Label { folder }),
                    Do::Tag { tag } => Some(Action::Tag { tag: tag.clone() }),
                    Do::Archive => Some(Action::Archive),
                    Do::Trash => Some(Action::Trash),
                    Do::Read => Some(Action::Read { on: true }),
                    Do::Star => Some(Action::Star { on: true }),
                    Do::Silence => {
                        self.write(|c| {
                            c.execute("UPDATE messages SET silenced = 1 WHERE id = ?1", [id])?;
                            Ok(())
                        })?;
                        None
                    }
                };
                if let Some(action) = action {
                    // One rule failing on one message (already moved, no such folder) stops nothing else.
                    if let Ok(done) = self.act_messages(&[id], &action) {
                        undo.and(done);
                    }
                }
            }
            // What a rule did says nothing about what the person likes.
            self.write(|c| {
                c.execute("DELETE FROM history WHERE message_id = ?1 AND action != 'open'", [&message_id])?;
                Ok(())
            })?;
        }
        Ok(undo)
    }

    /// Runs every enabled rule over newly arrived messages.
    pub fn apply_rules(&self, ids: &[i64]) -> Result<()> {
        let rules: Vec<Rule> = self.rules()?.into_iter().filter(|r| r.enabled).collect();
        self.run_rules(&rules, ids, false).map(drop)
    }

    /// Keeps rules in step with folders that were renamed or deleted: (server name, shown name,
    /// new shown name or `None` if it is gone). Returns how many rules had to be turned off.
    pub fn rules_follow_folders(&self, account: i64, changes: &[(String, String, Option<String>)]) -> Result<usize> {
        // A rule for every account stays as it is while another account has a folder so named.
        let elsewhere: Vec<String> =
            self.folders()?.into_iter().filter(|f| f.account_id != account).flat_map(|f| [f.name, f.label]).collect();
        let mut off = 0;
        for mut rule in self.rules()?.into_iter().filter(|r| r.account_id.is_none_or(|a| a == account)) {
            let (mut changed, mut gone) = (false, false);
            for action in &mut rule.actions {
                let (Do::Move { folder } | Do::Label { folder }) = action else { continue };
                if rule.account_id.is_none() && elsewhere.contains(folder) {
                    continue;
                }
                match changes.iter().find(|c| *folder == c.0 || *folder == c.1) {
                    Some((_, _, Some(label))) => (*folder, changed) = (label.clone(), true),
                    Some((_, _, None)) => gone = true,
                    None => {}
                }
            }
            if gone && rule.enabled {
                (rule.enabled, changed) = (false, true);
                off += 1;
            }
            if changed {
                self.save_rule(&rule)?;
            }
        }
        Ok(off)
    }

    /// The same for a tag. A rule that only added a deleted tag is turned off.
    pub(crate) fn rules_follow_tag(&self, old: &str, new: Option<&str>) -> Result<usize> {
        let mut off = 0;
        for mut rule in self.rules()? {
            let names = |a: &Do| matches!(a, Do::Tag { tag } if tag.to_lowercase() == old.to_lowercase());
            if !rule.actions.iter().any(names) {
                continue;
            }
            match new {
                Some(new) => rule.actions.iter_mut().filter(|a| names(a)).for_each(|a| *a = Do::Tag { tag: new.into() }),
                None if rule.actions.iter().all(names) => {
                    off += usize::from(rule.enabled);
                    rule.enabled = false;
                }
                None => rule.actions.retain(|a| !names(a)),
            }
            self.save_rule(&rule)?;
        }
        Ok(off)
    }

    pub fn dismiss_suggestion(&self, key: &str) -> Result<()> {
        self.write(|c| {
            c.execute("INSERT OR IGNORE INTO dismissed VALUES (?1)", [key])?;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Account, Flags, Parsed, Security, Server};
    use crate::store::Store;

    fn facts() -> Facts {
        Facts {
            id: 1,
            account: 1,
            from_name: "Shop".into(),
            bulk: true,
            seen: false,
            from: "Shop news@shop.example".into(),
            from_addr: "news@shop.example".into(),
            to: "me@example.com".into(),
            subject: "50% OFF today".into(),
            body: "buy".into(),
            list: "news.shop.example".into(),
            attach: false,
            size: 20_480,
            date: 1_000_000,
        }
    }

    #[test]
    fn conditions_match_the_way_they_read() {
        let c = |field, test, value: &str| Condition { field, test, value: value.into() };
        let now = 1_000_000 + 10 * 86_400;
        for (condition, expected) in [
            (c(Field::From, Test::Is, "News@Shop.example"), true),
            (c(Field::From, Test::Contains, "shop"), true),
            (c(Field::From, Test::Ends, "@shop.example"), true),
            (c(Field::Subject, Test::Lacks, "invoice"), true),
            (c(Field::Subject, Test::Contains, ""), false),
            (c(Field::Size, Test::Over, "10"), true),
            (c(Field::Age, Test::Over, "30"), false),
            (c(Field::Attachment, Test::Lacks, ""), true),
            (c(Field::List, Test::Contains, ""), true),
            (c(Field::List, Test::Lacks, ""), false),
        ] {
            assert_eq!(holds(&condition, &facts(), now), expected, "{condition:?}");
        }
        let mut rule = Rule {
            conditions: vec![c(Field::Subject, Test::Contains, "off"), c(Field::To, Test::Contains, "nobody")],
            ..Default::default()
        };
        assert!(!matches(&rule, &facts(), now));
        rule.all = false;
        assert!(matches(&rule, &facts(), now));
        rule.account_id = Some(2);
        assert!(!matches(&rule, &facts(), now));
        assert!(!matches(&Rule::default(), &facts(), now), "a rule without conditions matches nothing");
    }

    #[test]
    fn folders_get_filing_suggestions_and_rules_fill_them() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = Store::open(&dir.path().join("mail.db"), &"a".repeat(64)).expect("open");
        let nowhere = Server { host: "127.0.0.1".into(), port: 1, security: Security::Plain };
        let account = store
            .add_account(&Account { email: "me@example.test".into(), imap: nowhere.clone(), smtp: nowhere, ..Default::default() })
            .expect("account");
        let folder = |name: &str, label: &str, role: &str| (name.to_string(), label.to_string(), role.to_string());
        let folders = store
            .set_folders(
                account,
                &[
                    folder("INBOX", "Inbox", "inbox"),
                    folder("Receipts", "Receipts", ""),
                    folder("Work.GitHub", "Work / GitHub", ""),
                    folder("Trips", "Trips", ""),
                ],
            )
            .expect("folders");
        let id = |name: &str| folders.iter().find(|f| f.1 == name).expect("folder").0;

        let mut uid = 0;
        let mut mail = |into: &str, from: &str, count: usize| {
            let batch: Vec<_> = (0..count)
                .map(|_| {
                    uid += 1;
                    let p = Parsed {
                        message_id: format!("{uid}@x"),
                        thread: format!("{uid}@x"),
                        from_addr: from.into(),
                        date: crate::now(),
                        ..Default::default()
                    };
                    (uid, p, Flags { seen: true, ..Default::default() }, None)
                })
                .collect();
            store.insert(account, id(into), &batch).expect("insert")
        };
        mail("Receipts", "billing@shop.test", 3);
        mail("INBOX", "billing@shop.test", 2);
        mail("INBOX", "notifications@github.test", 2);
        // Mostly left in the inbox: not something to file.
        mail("Trips", "friend@example.test", 3);
        mail("INBOX", "friend@example.test", 10);

        let ideas = store.analyze(None).expect("analysis").suggestions;
        let filed: Vec<(String, Do)> = ideas.iter().map(|i| (i.rule.conditions[0].value.clone(), i.rule.actions[0].clone())).collect();
        assert_eq!(
            filed,
            [
                ("billing@shop.test".to_string(), Do::Move { folder: "Receipts".into() }),
                ("notifications@github.test".to_string(), Do::Move { folder: "Work / GitHub".into() }),
            ]
        );

        // The shown name of a nested folder is enough for a rule to find it.
        for idea in &ideas {
            store.save_rule(&idea.rule).expect("save");
            let inbox = store.matching(&idea.rule, &store.inbox_ids(None).expect("inbox")).expect("match");
            store.run_rule(&idea.rule, &inbox).expect("run");
        }
        let count = |name: &str| store.uids(id(name)).expect("uids").len();
        let waiting: i64 = store
            .read(|c| Ok(c.query_row("SELECT count(*) FROM messages WHERE folder_id = ?1", [id("Work.GitHub")], |r| r.get(0))?))
            .expect("count");
        assert_eq!(waiting, 2, "moved into the nested folder");
        assert_eq!(count("INBOX"), 10, "only the friend's mail stays");
    }

    #[test]
    fn rules_add_tags_that_filter_lists_and_follow_renames() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = Store::open(&dir.path().join("mail.db"), &"b".repeat(64)).expect("open");
        let nowhere = Server { host: "127.0.0.1".into(), port: 1, security: Security::Plain };
        let account = store
            .add_account(&Account { email: "me@example.test".into(), imap: nowhere.clone(), smtp: nowhere, ..Default::default() })
            .expect("account");
        let folder = |name: &str, role: &str| (name.to_string(), name.to_string(), role.to_string());
        let folders = store.set_folders(account, &[folder("INBOX", "inbox"), folder("Bills", "")]).expect("folders");
        let batch: Vec<_> = ["power@x.test", "friend@x.test"]
            .iter()
            .enumerate()
            .map(|(n, from)| {
                let p = Parsed {
                    message_id: format!("{n}@t"),
                    thread: format!("{n}@t"),
                    from_addr: (*from).into(),
                    date: crate::now(),
                    ..Default::default()
                };
                (n as u32 + 1, p, Flags { seen: true, ..Default::default() }, None)
            })
            .collect();
        let new = store.insert(account, folders[0].0, &batch).expect("insert");

        // One rule files and tags at once.
        let rule = Rule {
            conditions: vec![Condition { field: Field::From, test: Test::Is, value: "power@x.test".into() }],
            actions: vec![Do::Move { folder: "Bills".into() }, Do::Tag { tag: "to pay".into() }],
            ..Default::default()
        };
        store.save_rule(&rule).expect("save");
        let undo = store.run_rule(&rule, &store.matching(&rule, &new).expect("match")).expect("run");
        let listed = |view: &str, filter: &str| store.list(view, None, filter, 10).expect("list");
        let bills = format!("folder:{}", folders[1].0);
        assert_eq!(listed(&bills, "")[0].tags, ["to pay"]);
        assert_eq!(listed("tag:to pay", "").len(), 1);
        assert_eq!(listed("inbox", "tag:\"to pay\"").len(), 0);
        assert_eq!(listed("inbox", "is:unread").len(), 0);
        assert_eq!(listed("inbox", "").len(), 1);
        assert_eq!(store.search("tag:\"to pay\"", None, 10).expect("search").len(), 1);
        assert_eq!(listed("inbox", "tag:\"x' OR 1=1 --\"").len(), 0, "a filter is only ever a value");

        store.undo(undo).expect("undo");
        assert_eq!(listed("inbox", "").len(), 2);
        assert!(listed("tag:to pay", "").is_empty(), "Undo takes the tag off too");

        store.rename_tag("to pay", "Due").expect("rename tag");
        assert_eq!(store.rules().expect("rules")[0].actions[1], Do::Tag { tag: "Due".into() });
        let renamed = [("Bills".into(), "Bills".into(), Some("Money / Bills".into()))];
        assert_eq!(store.rules_follow_folders(account, &renamed).expect("follow"), 0);
        assert_eq!(store.rules().expect("rules")[0].actions[0], Do::Move { folder: "Money / Bills".into() });
        let deleted = [("x".into(), "Money / Bills".into(), None)];
        assert_eq!(store.rules_follow_folders(account, &deleted).expect("follow"), 1);
        assert!(!store.rules().expect("rules")[0].enabled, "a rule filing into a deleted folder is off");
        assert_eq!(store.delete_tag("due").expect("delete tag"), 0);
        assert_eq!(store.rules().expect("rules")[0].actions.len(), 1);
    }
}
