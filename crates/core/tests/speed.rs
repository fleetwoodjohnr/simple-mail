//! The speed budgets, on a generated mailbox of 100,000 messages:
//!   cargo test --release -p simple-mail-core --test speed -- --ignored --nocapture
//! With SIMPLE_MAIL_SPEED_DIR set the mailbox is left there, for measuring the app's start.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use simple_mail_core::content::{self, View};
use simple_mail_core::model::{Account, Flags, Parsed, Security, Server};
use simple_mail_core::secrets::Secrets;
use simple_mail_core::store::{Action, Store};

const COUNT: usize = 100_000;
const WORDS: [&str; 16] = [
    "project", "invoice", "meeting", "holiday", "report", "update", "lunch", "release", "budget", "design", "travel", "order", "welcome",
    "reminder", "photos", "schedule",
];

fn timed<T>(what: &str, budget: Duration, work: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let out = work();
    let took = start.elapsed();
    println!("{what:<28} {took:>10.2?}  (budget {budget:?})");
    assert!(took < budget, "{what} took {took:?}, over {budget:?}");
    out
}

#[test]
#[ignore = "takes a while; run by hand in release mode"]
fn a_large_mailbox_stays_fast() {
    let kept = std::env::var_os("SIMPLE_MAIL_SPEED_DIR").map(PathBuf::from);
    let temporary = tempfile::tempdir().expect("tempdir");
    let dir = kept.unwrap_or_else(|| temporary.path().to_path_buf());
    std::fs::create_dir_all(&dir).expect("dir");
    let key = simple_mail_core::random_hex::<32>().expect("key");
    Secrets::file(dir.join("secrets.json")).set("database-key", &key).expect("secret");

    let store = Store::open(&dir.join("mail.db"), &key).expect("open");
    let nowhere = Server { host: "127.0.0.1".into(), port: 1, security: Security::Plain };
    let account = store
        .add_account(&Account {
            email: "me@example.test".into(),
            color: "#206be3".into(),
            imap: nowhere.clone(),
            smtp: nowhere,
            ..Default::default()
        })
        .expect("account");
    let folders = store
        .set_folders(account, &[("INBOX".into(), "Inbox".into(), "inbox".into()), ("Archive".into(), "Archive".into(), "archive".into())])
        .expect("folders");

    let now = simple_mail_core::now();
    let start = Instant::now();
    for chunk in (0..COUNT).collect::<Vec<_>>().chunks(1000) {
        let batch: Vec<(u32, Parsed, Flags, Option<Vec<u8>>)> = chunk
            .iter()
            .map(|&i| {
                let (a, b) = (WORDS[i % WORDS.len()], WORDS[(i / 7) % WORDS.len()]);
                let from = format!("person{}@example.test", i % 500);
                let subject = format!("{a} {b} number {i}");
                let text = format!("Hello, this is about the {a} and the {b}. {}", "More words follow here. ".repeat(8));
                let raw = (i >= COUNT - 2000).then(|| {
                    format!("From: {from}\r\nTo: me@example.test\r\nSubject: {subject}\r\nContent-Type: text/html\r\n\r\n<p>{text}</p><a href=\"https://example.test/{i}\">link</a>").into_bytes()
                });
                let parsed = Parsed {
                    message_id: format!("{i}@example.test"),
                    thread: format!("{}@example.test", i - i % 3),
                    subject,
                    from_name: format!("Person {}", i % 500),
                    from_addr: from,
                    recipients: "me@example.test".into(),
                    date: now - (COUNT - i) as i64 * 300,
                    size: 4000,
                    snippet: text.chars().take(120).collect(),
                    text,
                    ..Default::default()
                };
                (i as u32 + 1, parsed, Flags { seen: i % 9 != 0, ..Default::default() }, raw)
            })
            .collect();
        store.insert(account, folders[0].0, &batch).expect("insert");
    }
    println!("generated {COUNT} messages in {:?}", start.elapsed());
    // A first sync goes through the same path: its cost must not grow with the size of the folder.
    assert!(start.elapsed() < Duration::from_secs(120), "storing messages is too slow");
    drop(store);

    let store = timed("open the database", Duration::from_millis(500), || Store::open(&dir.join("mail.db"), &key).expect("reopen"));
    timed("folder list and counts", Duration::from_millis(200), || store.folders().expect("folders"));
    let rows = timed("inbox list", Duration::from_millis(200), || store.list("inbox", None, "", 300).expect("list"));
    assert_eq!(rows.len(), 300);
    for query in ["pro", "project", "invoice budget", "from:person42 report", "number 99999"] {
        let found = timed(&format!("search {query:?}"), Duration::from_millis(50), || store.search(query, None, 100).expect("search"));
        assert!(!found.is_empty(), "{query}");
    }
    timed("rate new mail", Duration::from_secs(10), || store.rate_new().expect("rate"));
    timed("rate the inbox again", Duration::from_secs(10), || store.rate_inbox().expect("rate"));
    timed("important mail", Duration::from_millis(200), || store.list("inbox", None, "is:important", 300).expect("list"));
    timed("mail waiting for a reply", Duration::from_millis(500), || store.list("inbox", None, "is:waiting", 300).expect("list"));
    let analysis = timed("analyze the inbox", Duration::from_secs(5), || store.analyze(None).expect("analyze"));
    assert_eq!(analysis.total, COUNT);
    timed("inbox report", Duration::from_secs(5), || store.report(None, Some(7)).expect("report"));
    let id = rows[0].id;
    timed("open a message", Duration::from_millis(50), || {
        store.thread(id).expect("thread");
        let raw = store.raw(id).expect("raw").expect("downloaded");
        content::render(&raw, &View { dark: false, image_proxy: None })
    });
    timed("archive", Duration::from_millis(16), || store.act(&[id], &Action::Archive).expect("act"));
}
