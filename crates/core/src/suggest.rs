//! What an inbox is made of, and the rules that would tidy it: drawn from what the person does and
//! from what is there. Every count comes from the same matching the rules themselves use.

use std::collections::{BTreeMap, HashMap, HashSet};

use rusqlite::OptionalExtension;
use serde::Serialize;

use crate::insight::kind;
use crate::model::{Folder, Kind};
use crate::rules::{Condition, Do, Facts, Field, Rule, Test, matches, moves};
use crate::store::Store;
use crate::{Result, now};

#[derive(Debug, Clone, Serialize)]
pub struct Suggestion {
    pub key: String,
    pub detail: String,
    /// Inbox messages it would act on now, so that the window can add up several without counting twice.
    pub ids: Vec<i64>,
    /// A few of their subjects.
    pub samples: Vec<String>,
    pub rule: Rule,
}

#[derive(Debug, Clone, Serialize)]
pub struct Sender {
    pub addr: String,
    pub name: String,
    pub kind: Kind,
    pub count: usize,
    pub opened: usize,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Analysis {
    pub total: usize,
    pub unread: usize,
    /// Over 30 days old.
    pub old: usize,
    pub people: usize,
    pub lists: usize,
    pub automated: usize,
    /// Messages the person's own rules would already file.
    pub ruled: usize,
    /// Who sends the most.
    pub senders: Vec<Sender>,
    pub suggestions: Vec<Suggestion>,
}

/// Domains where anyone can have an address: the domain says nothing about the sender.
const SHARED: [&str; 24] = [
    "gmail.com",
    "googlemail.com",
    "outlook.com",
    "hotmail.com",
    "live.com",
    "msn.com",
    "icloud.com",
    "me.com",
    "mac.com",
    "yahoo.com",
    "yahoo.co.uk",
    "ymail.com",
    "rocketmail.com",
    "aol.com",
    "fastmail.com",
    "fastmail.fm",
    "zoho.com",
    "gmx.com",
    "gmx.net",
    "gmx.de",
    "proton.me",
    "protonmail.com",
    "pm.me",
    "web.de",
];
// ponytail: English subjects only, like the pressing words in insight.rs.
const RECEIPTS: [&str; 7] =
    ["receipt", "invoice", "order confirmation", "order confirmed", "payment received", "payment confirmation", "billing statement"];

const MOST: usize = 40;

/// Suggestions being put together.
struct Ideas<'a> {
    open: &'a [Facts],
    folders: &'a [Folder],
    dismissed: HashSet<String>,
    /// Senders, lists and subjects that the person's rules already name.
    known: HashSet<String>,
    claimed: HashSet<i64>,
    now: i64,
    out: Vec<Suggestion>,
}

fn condition(field: Field, test: Test, value: &str) -> Condition {
    Condition { field, test, value: value.into() }
}

fn from_is(addr: &str) -> Vec<Condition> {
    vec![condition(Field::From, Test::Is, addr)]
}

impl Ideas<'_> {
    /// Offers a rule unless it was turned down or an own rule covers it. Its mail is then taken, so
    /// that ideas that come later are about something else.
    fn offer(&mut self, key: String, detail: String, mut rule: Rule) {
        rule.conditions.retain(|c| c.value.is_empty() || !self.known.contains(&c.value.to_lowercase()));
        if rule.conditions.is_empty() || self.dismissed.contains(&key) || self.out.iter().any(|s| s.key == key) {
            return;
        }
        let found: Vec<&Facts> = self.open.iter().filter(|f| matches(&rule, f, self.now)).collect();
        let mut samples: Vec<String> = Vec::new();
        for f in &found {
            if samples.len() < 3 && !f.subject.is_empty() && !samples.contains(&f.subject) {
                samples.push(f.subject.clone());
            }
        }
        let ids: Vec<i64> = found.iter().map(|f| f.id).collect();
        self.claimed.extend(&ids);
        self.known.extend(rule.conditions.iter().filter(|c| c.field == Field::From).map(|c| c.value.to_lowercase()));
        self.out.push(Suggestion { key, detail, ids, samples, rule });
    }

    fn sender(&mut self, what: &str, from: &str, detail: String, actions: Vec<Do>, account_id: Option<i64>) {
        let rule = Rule { name: from.into(), conditions: from_is(from), actions, account_id, ..Default::default() };
        self.offer(format!("{what}:{from}"), detail, rule);
    }

    /// Unclaimed mail of one account, sorted into groups by `key`; mail without one is left out.
    fn groups(&self, account: i64, key: impl Fn(&Facts) -> Option<String>) -> BTreeMap<String, Vec<&Facts>> {
        let mut out: BTreeMap<String, Vec<&Facts>> = BTreeMap::new();
        for f in self.open.iter().filter(|f| f.account == account && !self.claimed.contains(&f.id)) {
            if let Some(key) = key(f) {
                out.entry(key).or_default().push(f);
            }
        }
        out
    }

    /// The account's folder with one of these names, else the first name for a new one.
    fn folder(&self, account: i64, names: &[&str]) -> Do {
        let leaf = |f: &Folder| f.label.rsplit(" / ").next().unwrap_or(&f.label).to_lowercase();
        let found = names
            .iter()
            .find_map(|name| self.folders.iter().find(|f| f.account_id == account && f.role.is_empty() && leaf(f) == name.to_lowercase()));
        Do::Move { folder: found.map_or_else(|| names[0].to_string(), |f| f.label.clone()) }
    }
}

fn kind_of(f: &Facts) -> Kind {
    kind(f.bulk, &f.from_addr)
}

fn opened(group: &[&Facts]) -> usize {
    group.iter().filter(|f| f.seen).count()
}

/// `[Project] Something changed` → `Project`.
fn subject_tag(subject: &str) -> Option<&str> {
    let mut rest = subject.trim();
    while let Some(cut) = rest.get(..3).filter(|p| p.eq_ignore_ascii_case("re:")).and_then(|_| rest.get(3..)) {
        rest = cut.trim_start();
    }
    let tag = rest.strip_prefix('[')?.split_once(']')?.0;
    ((2..=40).contains(&tag.chars().count()) && tag.chars().any(char::is_alphabetic)).then_some(tag)
}

/// A name for a folder from a domain: `mail.github.com` and `github.co.uk` → `Github`.
fn company(domain: &str) -> String {
    let parts: Vec<&str> = domain.split('.').collect();
    let end = parts.len().saturating_sub(2);
    let at = if end > 0 && ["co", "com", "org", "net", "ac", "gov"].contains(&parts[end]) { end - 1 } else { end };
    let mut letters = parts[at].chars();
    letters.next().map_or(String::new(), |c| c.to_uppercase().chain(letters).collect())
}

/// Whether a folder's own name is a word of the sender's name or address (the ending, like
/// "com", doesn't count).
fn named_after(folder: &str, addr: &str, name: &str) -> bool {
    let leaf = folder.rsplit(" / ").next().unwrap_or(folder).to_lowercase();
    if leaf.chars().count() < 3 {
        return false;
    }
    let addr = addr.rsplit_once('.').map_or(addr, |a| a.0);
    let name = name.to_lowercase();
    addr.split(|c: char| !c.is_alphanumeric())
        .chain(name.split(|c: char| !c.is_alphanumeric()))
        .any(|word| word == leaf || leaf.strip_suffix('s') == Some(word))
}

/// (sender, folder, account, how many)
type Filed = (String, String, i64, i64);

impl Store {
    /// The make-up of the inboxes, or of one, and the rules worth offering for them.
    pub fn analyze(&self, account: Option<i64>) -> Result<Analysis> {
        let now = now();
        let rules = self.rules()?;
        let folders = self.folders()?;
        let own: Vec<String> = self.accounts()?.into_iter().map(|a| a.email.to_lowercase()).collect();
        let facts = self.facts(&self.inbox_ids(account)?, false)?;

        let count = |test: &dyn Fn(&Facts) -> bool| facts.iter().filter(|f| test(f)).count();
        let mut senders: HashMap<String, Sender> = HashMap::new();
        for f in &facts {
            let s = senders.entry(f.from_addr.to_lowercase()).or_insert_with_key(|addr| Sender {
                addr: addr.clone(),
                name: f.from_name.clone(),
                kind: kind_of(f),
                count: 0,
                opened: 0,
            });
            s.count += 1;
            s.opened += usize::from(f.seen);
        }
        let mut senders: Vec<Sender> = senders.into_values().filter(|s| s.count > 1).collect();
        senders.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.addr.cmp(&b.addr)));
        senders.truncate(12);
        let mut analysis = Analysis {
            total: facts.len(),
            unread: count(&|f| !f.seen),
            old: count(&|f| f.date < now - 30 * 86_400),
            people: count(&|f| kind_of(f) == Kind::Person),
            lists: count(&|f| kind_of(f) == Kind::List),
            automated: count(&|f| kind_of(f) == Kind::Automated),
            senders,
            ..Default::default()
        };

        // Mail that a rule in force already files needs no new one, only a run.
        // ponytail: rules on the text of a message are left out, as that means reading every message.
        let filing: Vec<&Rule> = rules
            .iter()
            .filter(|r| r.enabled && r.actions.iter().any(moves) && r.conditions.iter().all(|c| c.field != Field::Body))
            .collect();
        let (ruled, open): (Vec<Facts>, Vec<Facts>) = facts.into_iter().partition(|f| filing.iter().any(|r| matches(r, f, now)));
        analysis.ruled = ruled.len();

        let dismissed =
            self.read(|c| Ok(c.prepare("SELECT key FROM dismissed")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?))?;
        let conditions = || rules.iter().flat_map(|r| &r.conditions);
        let known = conditions()
            .filter(|c| matches!(c.field, Field::From | Field::List | Field::Subject) && !c.value.trim().is_empty())
            .map(|c| c.value.trim().to_lowercase())
            .collect();
        let mut ideas = Ideas { open: &open, folders: &folders, dismissed, known, claimed: HashSet::new(), now, out: Vec::new() };

        self.habits(&mut ideas)?;
        for (from, folder, at, n) in self.already_filed()? {
            if account.is_none_or(|a| a == at) {
                let detail = format!("{n} messages from this sender are filed in {folder}.");
                ideas.sender("move", &from, detail, vec![Do::Move { folder }], Some(at));
            }
        }
        let mut accounts: Vec<i64> = open.iter().map(|f| f.account).collect();
        accounts.sort_unstable();
        accounts.dedup();
        for at in accounts {
            from_contents(&mut ideas, at, &own);
        }
        if !conditions().any(|c| c.field == Field::List && c.value.trim().is_empty()) {
            old_lists(&mut ideas, account);
        }
        ideas.out.sort_by_key(|s| std::cmp::Reverse(s.ids.len()));
        ideas.out.truncate(MOST);
        analysis.suggestions = ideas.out;
        Ok(analysis)
    }

    /// A sender whose mail is deleted, archived or moved at least four times in five.
    fn habits(&self, ideas: &mut Ideas) -> Result<()> {
        let found = self.read(|c| {
            let mut s = c.prepare(
                "SELECT from_addr, count(DISTINCT message_id),
                        count(DISTINCT CASE WHEN action = 'trash' AND unread THEN message_id END),
                        count(DISTINCT CASE WHEN action = 'archive' THEN message_id END)
                 FROM history WHERE from_addr != '' GROUP BY from_addr HAVING count(DISTINCT message_id) >= 3",
            )?;
            let senders =
                s.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)?)))?;
            let mut found = Vec::new();
            for row in senders {
                let (from, total, deleted, archived) = row?;
                if total >= 5 && deleted * 5 >= total * 4 {
                    found.push(("delete", from, format!("You deleted {deleted} of {total} messages without reading them."), Do::Trash));
                } else if total >= 5 && archived * 5 >= total * 4 {
                    found.push(("archive", from, format!("You archived {archived} of {total} messages."), Do::Archive));
                } else if let Some((folder, moved)) = c
                    .query_row(
                        "SELECT f.label, count(DISTINCT h.message_id) n FROM history h JOIN folders f ON f.name = h.folder AND f.role = ''
                         WHERE h.from_addr = ?1 AND h.action = 'move' GROUP BY f.label ORDER BY n DESC LIMIT 1",
                        [&from],
                        |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)),
                    )
                    .optional()?
                    && moved * 5 >= total * 4
                {
                    found.push(("move", from, format!("You moved {moved} of {total} messages to {folder}."), Do::Move { folder }));
                }
            }
            Ok(found)
        })?;
        for (what, from, detail, action) in found {
            ideas.sender(what, &from, detail, vec![action], None);
        }
        Ok(())
    }

    /// Senders whose mail is mostly in one of the person's folders, however it got there (webmail,
    /// another app).
    fn already_filed(&self) -> Result<Vec<Filed>> {
        self.read(|c| {
            let mut s = c.prepare(
                "WITH s AS (
                   SELECT lower(m.from_addr) addr, m.message_id, m.account_id, f.id folder, f.role, f.label
                   FROM messages m JOIN folders f ON f.id = m.folder_id
                   WHERE f.role IN ('', 'inbox', 'archive') AND m.from_addr != ''
                     AND lower(m.from_addr) NOT IN (SELECT lower(data ->> 'email') FROM accounts)),
                 per AS (
                   SELECT addr, account_id, folder, label, count(DISTINCT message_id) n FROM s
                   WHERE role = '' GROUP BY addr, folder HAVING n >= 3),
                 tot AS (
                   SELECT addr, account_id, count(DISTINCT message_id) total,
                          count(DISTINCT CASE WHEN role = '' THEN message_id END) filed
                   FROM s WHERE addr IN (SELECT addr FROM per) GROUP BY addr, account_id)
                 SELECT per.addr, per.label, per.account_id, per.n FROM per JOIN tot USING (addr, account_id)
                 WHERE per.n * 5 >= tot.filed * 4 AND per.n * 2 >= tot.total ORDER BY per.n DESC LIMIT 20",
            )?;
            Ok(s.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<rusqlite::Result<_>>()?)
        })
    }
}

/// Ideas from what one account's inbox holds, the most telling first.
fn from_contents(ideas: &mut Ideas, account: i64, own: &[String]) {
    let filing = |name: &str, conditions: Vec<Condition>, action: Do| Rule {
        name: name.into(),
        account_id: Some(account),
        all: false,
        conditions,
        actions: vec![action],
        ..Default::default()
    };
    let sender = |f: &Facts| (!f.from_addr.is_empty()).then(|| f.from_addr.to_lowercase());

    // A folder named after a sender: the way to fill a folder that was just made.
    let folders = ideas.folders;
    for folder in folders.iter().filter(|f| f.account_id == account && f.role.is_empty()) {
        let groups = ideas.groups(account, sender);
        let named: Vec<String> =
            groups.into_iter().filter(|(addr, mail)| named_after(&folder.label, addr, &mail[0].from_name)).map(|g| g.0).collect();
        for from in named {
            let detail = format!("The sender’s name matches your {} folder.", folder.label);
            ideas.sender("move", &from, detail, vec![Do::Move { folder: folder.label.clone() }], Some(account));
        }
    }

    let receipt = |f: &Facts| {
        let subject = f.subject.to_lowercase();
        RECEIPTS.iter().find(|word| subject.contains(**word)).map(|word| word.to_string())
    };
    let groups = ideas.groups(account, receipt);
    let (n, people) = groups.values().flatten().fold((0, 0), |(n, p), f| (n + 1, p + usize::from(kind_of(f) == Kind::Person)));
    if n >= 3 && people * 2 < n {
        let words: Vec<Condition> = groups.keys().map(|word| condition(Field::Subject, Test::Contains, word)).collect();
        let but = if people > 0 { format!(" {people} of them are from people, so look before you accept.") } else { String::new() };
        let folder = ideas.folder(account, &["Receipts", "Invoices", "Bills", "Finance", "Orders", "Purchases"]);
        let detail = format!("{n} messages are receipts, invoices or order confirmations.{but}");
        ideas.offer(format!("receipts:{account}"), detail, filing("Receipts and bills", words, folder));
    }

    let list = |f: &Facts| {
        let id = f.list.trim().to_lowercase();
        if !id.is_empty() { Some(format!("list:{id}")) } else { sender(f).filter(|_| f.bulk).map(|from| format!("from:{from}")) }
    };
    let names = |key: &str| match key.split_once(':') {
        Some(("list", id)) => condition(Field::List, Test::Contains, id),
        Some((_, from)) => condition(Field::From, Test::Is, from),
        None => condition(Field::From, Test::Is, key),
    };
    let never: Vec<(String, String, usize)> = ideas
        .groups(account, list)
        .into_iter()
        .filter(|(_, mail)| mail.len() >= 5 && opened(mail) == 0)
        .map(|(key, mail)| (key, mail[0].from_addr.to_lowercase(), mail.len()))
        .collect();
    for (key, from, n) in never {
        let detail = format!("None of {n} messages from this mailing list have been opened.");
        let mut rule = filing(&from, vec![names(&key)], Do::Read);
        rule.actions.push(Do::Archive);
        ideas.offer(format!("unread:{key}"), detail, rule);
    }

    let tags: Vec<(String, usize)> = ideas
        .groups(account, |f| subject_tag(&f.subject).map(|tag| format!("[{tag}]")))
        .into_iter()
        .filter(|(_, mail)| mail.len() >= 4)
        .map(|(tag, mail)| (tag, mail.len()))
        .collect();
    for (tag, n) in tags {
        // "[owner/project]" is filed under Project: a slash would put a folder inside another.
        let name = tag.trim_matches(['[', ']']).rsplit('/').next().unwrap_or(&tag).trim().to_string();
        if name.is_empty() {
            continue;
        }
        let action = ideas.folder(account, &[&name]);
        let detail = format!("{n} subjects start with {tag}.");
        ideas.offer(format!("tag:{account}:{tag}"), detail, filing(&tag, vec![condition(Field::Subject, Test::Contains, &tag)], action));
    }

    // Colleagues and friends aren't a company to file away.
    let machine = |mail: &[&Facts]| mail.iter().filter(|f| kind_of(f) != Kind::Person).count() * 2 > mail.len();
    let domain = |f: &Facts| {
        let domain = f.from_addr.rsplit_once('@')?.1.to_lowercase();
        let ours = own.iter().any(|a| a.ends_with(&format!("@{domain}")));
        (!ours && domain.contains('.') && !SHARED.contains(&domain.as_str())).then_some(domain)
    };
    let companies: Vec<(String, usize, usize)> = ideas
        .groups(account, domain)
        .into_iter()
        .map(|(domain, mail)| {
            let addresses = mail.iter().map(|f| f.from_addr.to_lowercase()).collect::<HashSet<_>>().len();
            (domain, if machine(&mail) { addresses } else { 0 }, mail.len())
        })
        .filter(|(_, addresses, n)| *addresses >= 2 && *n >= 5)
        .collect();
    for (domain, addresses, n) in companies {
        let action = ideas.folder(account, &[&company(&domain)]);
        let detail = format!("{n} messages from {addresses} addresses at {domain}.");
        let whole = vec![condition(Field::From, Test::Ends, &format!("@{domain}"))];
        ideas.offer(format!("company:{account}:{domain}"), detail, filing(&format!("Everything from {domain}"), whole, action));
    }

    let machines: Vec<(String, String, usize, usize)> = ideas
        .groups(account, |f| sender(f).filter(|_| kind_of(f) == Kind::Automated))
        .into_iter()
        .filter(|(_, mail)| mail.len() >= 5)
        .map(|(from, mail)| {
            let domain = from.rsplit_once('@').map_or("", |a| a.1).to_string();
            (from, domain, mail.len(), opened(&mail))
        })
        .collect();
    for (from, domain, n, opened) in machines {
        let action = ideas.folder(account, &[&company(&domain), "Notifications"]);
        ideas.sender("machine", &from, format!("{n} automated messages, {opened} of them opened."), vec![action], Some(account));
    }

    let read: Vec<(String, usize)> =
        ideas.groups(account, list).into_iter().filter(|(_, mail)| opened(mail) > 0).map(|(key, mail)| (key, mail.len())).collect();
    let n: usize = read.iter().map(|r| r.1).sum();
    if n >= 5 {
        let action = ideas.folder(account, &["Newsletters", "News", "Subscriptions"]);
        let lists = if read.len() == 1 { "a mailing list".into() } else { format!("{} mailing lists", read.len()) };
        let detail = format!("{n} messages from {lists} you do open, kept together to read when it suits you.");
        ideas.offer(format!("newsletters:{account}"), detail, filing("Newsletters", read.iter().map(|r| names(&r.0)).collect(), action));
    }
}

/// Mailing list mail that has been lying around, whichever list it is from.
fn old_lists(ideas: &mut Ideas, account: Option<i64>) {
    let rule = Rule {
        name: "Old mailing list mail".into(),
        account_id: account,
        conditions: vec![condition(Field::List, Test::Contains, ""), condition(Field::Age, Test::Over, "30")],
        actions: vec![Do::Archive],
        ..Default::default()
    };
    let old: Vec<&Facts> = ideas.open.iter().filter(|f| matches(&rule, f, ideas.now)).collect();
    let (n, unread) = (old.len(), old.len() - opened(&old));
    if n >= 10 {
        let detail = format!("{n} messages from mailing lists are over 30 days old, {unread} of them never opened.");
        ideas.offer("old:lists".into(), detail, rule);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Account, Flags, Parsed};

    #[test]
    fn names_are_read_from_subjects_and_domains() {
        assert_eq!(subject_tag("Re: RE: [owner/project] Fix"), Some("owner/project"));
        assert_eq!(subject_tag("[42] x"), None);
        assert_eq!(subject_tag("é [x]"), None);
        assert_eq!(company("mail.github.com"), "Github");
        assert_eq!(company("shop.co.uk"), "Shop");
        assert_eq!(company("localhost"), "Localhost");
    }

    struct Box {
        store: Store,
        account: i64,
        folders: Vec<(i64, String, String)>,
        uid: u32,
        _dir: tempfile::TempDir,
    }

    impl Box {
        fn new() -> Self {
            let dir = tempfile::tempdir().expect("tempdir");
            let store = Store::open(&dir.path().join("mail.db"), &"e".repeat(64)).expect("open");
            let account = store.add_account(&Account { email: "me@home.test".into(), ..Default::default() }).expect("account");
            let folder = |name: &str, role: &str| (name.to_string(), name.to_string(), role.to_string());
            let all = [folder("INBOX", "inbox"), folder("Archive", "archive"), folder("Invoices", ""), folder("Trash", "trash")];
            let folders = store.set_folders(account, &all).expect("folders");
            Box { store, account, folders, uid: 0, _dir: dir }
        }

        fn mail(&mut self, count: usize, from: &str, subject: &str, list: &str, seen: bool, age: i64) {
            let batch: Vec<_> = (0..count)
                .map(|_| {
                    self.uid += 1;
                    let id = format!("{}@x", self.uid);
                    let p = Parsed {
                        message_id: id.clone(),
                        thread: id,
                        from_addr: from.into(),
                        subject: subject.into(),
                        list_id: list.into(),
                        date: now() - age * 86_400,
                        ..Default::default()
                    };
                    (self.uid, p, Flags { seen, ..Default::default() }, None)
                })
                .collect();
            self.store.insert(self.account, self.folders[0].0, &batch).expect("insert");
        }
    }

    #[test]
    fn an_inbox_is_taken_apart_and_every_count_is_what_the_rule_does() {
        let mut b = Box::new();
        b.mail(3, "noreply@shop.test", "Your receipt", "", true, 1);
        b.mail(6, "deals@loud.test", "Sale", "deals.loud.test", false, 2);
        b.mail(4, "noreply@code.test", "[team/rocket] Build failed", "", true, 1);
        b.mail(3, "alerts@bank.test", "Balance", "", true, 1);
        b.mail(2, "no-reply@bank.test", "Statement ready", "", false, 1);
        b.mail(12, "weekly@garden.test", "Roses", "garden.test", true, 60);
        b.mail(9, "friend@pals.test", "Hello", "", true, 1);
        b.mail(9, "stranger@gmail.com", "Hi", "", true, 1);

        let a = b.store.analyze(Some(b.account)).expect("analysis");
        assert_eq!((a.total, a.unread, a.old, a.people, a.lists, a.automated, a.ruled), (48, 8, 12, 18, 18, 12, 0));
        assert_eq!((a.senders[0].addr.as_str(), a.senders[0].count), ("weekly@garden.test", 12));
        let summary: Vec<(&str, usize, String)> = a
            .suggestions
            .iter()
            .map(|s| {
                let does = s.rule.actions.iter().map(|a| if let Do::Move { folder } = a { folder.clone() } else { format!("{a:?}") });
                (s.rule.name.as_str(), s.ids.len(), does.collect::<Vec<_>>().join("+"))
            })
            .collect();
        assert_eq!(
            summary,
            [
                ("Newsletters", 12, "Newsletters".to_string()),
                ("Old mailing list mail", 12, "Archive".into()),
                ("deals@loud.test", 6, "Read+Archive".into()),
                ("Everything from bank.test", 5, "Bank".into()),
                ("[team/rocket]", 4, "rocket".into()),
                // The person's own folder for it is used, not a new one.
                ("Receipts and bills", 3, "Invoices".into()),
            ]
        );
        assert_eq!(a.suggestions[0].samples, ["Roses"]);

        // Accepting one files exactly what it said, and it isn't offered again.
        let loud = a.suggestions[2].clone();
        b.store.save_rule(&loud.rule).expect("save");
        let again = b.store.analyze(None).expect("analysis");
        assert_eq!(again.ruled, 6);
        assert!(again.suggestions.iter().all(|s| s.key != loud.key));
        let inbox = b.store.inbox_ids(None).expect("inbox");
        let (ran, _) = b.store.run_rules(&b.store.rules().expect("rules"), &inbox, false).expect("run");
        assert_eq!(ran.total, loud.ids.len());
        b.store.dismiss_suggestion("old:lists").expect("dismiss");
        assert!(b.store.analyze(None).expect("analysis").suggestions.iter().all(|s| s.key != "old:lists"));
    }

    #[test]
    fn several_rules_run_as_one_and_are_undone_as_one() {
        let mut b = Box::new();
        b.mail(2, "a@x.test", "One", "", false, 1);
        b.mail(1, "b@x.test", "Two", "", false, 1);
        let rule = |id: i64, value: &str, action: Do| Rule {
            id,
            conditions: vec![condition(Field::From, Test::Contains, value)],
            actions: vec![action],
            ..Default::default()
        };
        // The first moves what the second marks: the mark must still reach the server.
        let rules = [rule(1, "a@x.test", Do::Archive), rule(2, "x.test", Do::Read), rule(3, "nobody", Do::Trash)];
        let inbox = b.store.inbox_ids(Some(b.account)).expect("inbox");
        assert!(b.store.inbox_ids(Some(b.account + 1)).expect("inbox").is_empty());
        let (dry, undo) = b.store.run_rules(&rules, &inbox, true).expect("dry");
        assert_eq!((dry.total, dry.rules.as_slice(), undo.count()), (3, [(1, 2), (2, 3), (3, 0)].as_slice(), 0));
        let ops = || b.store.read(|c| Ok(c.query_row("SELECT count(*) FROM ops", [], |r| r.get::<_, i64>(0))?)).expect("ops");
        assert_eq!(ops(), 0, "a dry run changes nothing");

        let (ran, undo) = b.store.run_rules(&rules, &inbox, false).expect("run");
        assert_eq!(ran, dry);
        assert_eq!(ops(), 5, "three marks and two moves");
        assert_eq!(b.store.inbox_ids(None).expect("inbox").len(), 1);
        b.store.undo(undo).expect("undo");
        assert_eq!((b.store.inbox_ids(None).expect("inbox").len(), ops()), (3, 0));
        assert_eq!(b.store.list("inbox", None, "is:unread", 10).expect("list").len(), 3);
    }
}
