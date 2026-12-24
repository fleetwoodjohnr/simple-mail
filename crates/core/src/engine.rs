//! The running application: one worker per account, one clock for what happens later, and the
//! operations the window asks for.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use tokio::sync::Notify;
use tokio::task::JoinHandle;

use crate::account::{self, oauth};
use crate::calendar::{self, Calendar, dav, graph, ical};
use crate::content::{self, Body, Unsubscribe};
use crate::insight::Item;
use crate::model::{Account, Auth, Folder, Op, Row};
use crate::rules::{Field, Ran, Rule};
use crate::secrets::Secrets;
use crate::send::{self, Draft};
use crate::store::{Action, Head, Store, Undo};
use crate::suggest::Analysis;
use crate::sync::{self, Secret, Session};
use crate::{Error, Result, net, now};

/// Marks an outbox message as being handed over right now.
const SENDING: i64 = i64::MAX;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Event {
    /// Mail, folders or the outbox changed.
    Changed,
    CalendarChanged,
    Status {
        account: i64,
        state: &'static str,
        error: String,
    },
    NewMail {
        id: i64,
        from: String,
        subject: String,
    },
    Reminder {
        title: String,
        body: String,
    },
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Template {
    pub name: String,
    pub body: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Download whole messages this many days back; older ones when opened. 0 is everything.
    pub download_days: i64,
    pub undo_send_seconds: i64,
    pub notifications: bool,
    /// Load remote pictures without asking.
    pub images: bool,
    /// Senders whose pictures are loaded.
    pub image_senders: Vec<String>,
    pub templates: Vec<Template>,
    /// Saved views, kept for the window as it writes them.
    pub views: Vec<serde_json::Value>,
    /// Accounts that were given their first view, so that a deleted one stays deleted.
    pub views_seeded: Vec<i64>,
    pub microsoft_client: String,
    pub google_client: String,
    pub google_secret: String,
    /// Closing the window leaves the app running.
    pub background: bool,
    pub updates: bool,
    pub update_seen: i64,
    pub update_checked: i64,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            download_days: 365,
            undo_send_seconds: 10,
            notifications: true,
            images: false,
            image_senders: vec![],
            templates: vec![],
            views: vec![],
            views_seeded: vec![],
            microsoft_client: option_env!("SIMPLE_MAIL_MICROSOFT_CLIENT_ID").unwrap_or_default().into(),
            google_client: option_env!("SIMPLE_MAIL_GOOGLE_CLIENT_ID").unwrap_or_default().into(),
            google_secret: option_env!("SIMPLE_MAIL_GOOGLE_CLIENT_SECRET").unwrap_or_default().into(),
            background: true,
            updates: true,
            update_seen: 0,
            update_checked: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Outgoing {
    pub id: i64,
    pub to: String,
    pub subject: String,
    pub send_at: i64,
    pub error: String,
}

/// One message opened in the reader.
#[derive(Debug, Clone, Serialize)]
pub struct Message {
    pub body: Body,
    pub event: Option<Invite>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Invite {
    pub summary: String,
    pub location: String,
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
    pub organizer: String,
    pub attendees: Vec<String>,
    pub cancelled: bool,
}

/// Access tokens by (secret name, scope), with their expiry.
type Tokens = HashMap<(String, &'static str), (String, i64)>;

struct Worker {
    wake: Arc<Notify>,
    full: Arc<AtomicBool>,
    tasks: Vec<JoinHandle<()>>,
}

pub struct Engine {
    pub store: Store,
    secrets: Secrets,
    events: Box<dyn Fn(Event) + Send + Sync>,
    workers: Mutex<HashMap<i64, Worker>>,
    undo: Mutex<Vec<Undo>>,
    tokens: Mutex<Tokens>,
    /// A connection per account for opening messages that are not downloaded yet.
    reading: tokio::sync::Mutex<HashMap<i64, Session>>,
    /// Held while waiting changes are sent or folders are renamed or deleted, which would pull the
    /// names from under them. ponytail: one lock for all accounts; per account if it ever waits.
    changing: tokio::sync::Mutex<()>,
    pub data: PathBuf,
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(f).await.map_err(|_| Error::new("The operation stopped unexpectedly"))?
}

impl Engine {
    pub fn open(data: &Path, secrets: Secrets, events: impl Fn(Event) + Send + Sync + 'static) -> Result<Arc<Self>> {
        std::fs::create_dir_all(data)?;
        let database = data.join("mail.db");
        let key = match secrets.get("database-key")? {
            Some(key) => key,
            None if database.exists() => {
                return Err(Error::new("The key for the mail database is missing from the keyring. Unlock the keyring and start again"));
            }
            None => {
                let key = crate::random_hex::<32>()?;
                secrets.set("database-key", &key)?;
                key
            }
        };
        let store = Store::open(&database, &key)?;
        // A message cut off while being sent may or may not have gone: the person decides.
        store.write(|c| {
            c.execute(
                "UPDATE outbox SET send_at = ?1, error = 'Sending was interrupted. Check Sent before trying again.' WHERE send_at = ?2",
                params![SENDING - 1, SENDING],
            )?;
            Ok(())
        })?;
        Ok(Arc::new(Engine {
            store,
            secrets,
            events: Box::new(events),
            workers: Default::default(),
            undo: Default::default(),
            tokens: Default::default(),
            changing: Default::default(),
            reading: Default::default(),
            data: data.to_path_buf(),
        }))
    }

    pub fn secrets_in_keyring(&self) -> bool {
        self.secrets.in_keyring()
    }

    fn emit(&self, event: Event) {
        (self.events)(event);
    }

    fn changed(&self) {
        self.emit(Event::Changed);
    }

    pub fn settings(&self) -> Settings {
        self.store.setting("settings").ok().flatten().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }

    pub fn set_settings(&self, settings: &Settings) -> Result<()> {
        self.store.set_setting("settings", &serde_json::to_string(settings)?)
    }

    // ---------- credentials ----------

    fn pin(&self, account: &Account) -> Option<Vec<u8>> {
        net::is_local(&account.imap.host)
            .then(|| self.store.setting(&format!("pin:{}", account.email)).ok().flatten().and_then(|p| BASE64.decode(p).ok()))
            .flatten()
    }

    fn keep_pin(&self, account: &Account, pin: Option<Vec<u8>>) -> Result<()> {
        match pin {
            Some(der) => self.store.set_setting(&format!("pin:{}", account.email), &BASE64.encode(der)),
            None => Ok(()),
        }
    }

    async fn access_token(self: &Arc<Self>, name: String, auth: Auth, scope: &'static str) -> Result<String> {
        if let Some((token, expires)) = lock(&self.tokens).get(&(name.clone(), scope))
            && *expires > now() + 60
        {
            return Ok(token.clone());
        }
        let engine = self.clone();
        blocking(move || {
            let stored = engine.secrets.get(&name)?.ok_or_else(|| Error::new("Sign in to this account again"))?;
            let mut tokens: oauth::Tokens = serde_json::from_str(&stored)?;
            let (access, expires, replacement) = oauth::refresh(auth, &tokens, scope)?;
            if let Some(refresh) = replacement.filter(|r| *r != tokens.refresh) {
                tokens.refresh = refresh;
                engine.secrets.set(&name, &serde_json::to_string(&tokens)?)?;
            }
            lock(&engine.tokens).insert((name, scope), (access.clone(), expires));
            Ok(access)
        })
        .await
    }

    /// The password or token for the account's mail servers.
    async fn secret(self: &Arc<Self>, account: &Account) -> Result<Secret> {
        match account.auth {
            Auth::Password => self
                .secrets
                .get(&format!("password:{}", account.id))?
                .map(Secret)
                .ok_or_else(|| Error::new("The password is missing. Enter it again in Settings")),
            auth => {
                let scope = if auth == Auth::Microsoft { oauth::MICROSOFT_MAIL } else { oauth::GOOGLE_CALENDAR };
                Ok(Secret(self.access_token(format!("oauth:{}", account.id), auth, scope).await?))
            }
        }
    }

    async fn connect(self: &Arc<Self>, account: &Account) -> Result<Session> {
        let secret = self.secret(account).await?;
        let mut pin = self.pin(account);
        let session = sync::login(account, &secret, &mut pin).await?;
        self.keep_pin(account, pin)?;
        Ok(session)
    }

    // ---------- accounts ----------

    fn fill(&self, account: &mut Account) -> Result<()> {
        account.email = account.email.trim().to_string();
        if account.username.is_empty() {
            account.username = account.email.clone();
        }
        if self.store.accounts()?.iter().any(|a| a.id != account.id && a.email.eq_ignore_ascii_case(&account.email)) {
            return Err(Error::new("That account is already added"));
        }
        if account.color.is_empty() {
            let n = self.store.accounts()?.len();
            account.color = ["#206be3", "#0b8159", "#8456d5", "#d52954", "#ad5b09", "#0e7e7a", "#6761da", "#60728a"][n % 8].into();
        }
        Ok(())
    }

    /// Adds a password account after proving both servers accept it.
    pub async fn add_account(self: &Arc<Self>, mut account: Account, password: String) -> Result<i64> {
        self.fill(&mut account)?;
        // Google shows app passwords in groups of four.
        let password = if account.provider == "google" { password.split_whitespace().collect() } else { password };
        let secret = Secret(password.clone());
        let mut pin = None;
        sync::login(&account, &secret, &mut pin).await?;
        send::check(&account, &secret, pin.as_deref()).await?;
        let id = self.store.add_account(&account)?;
        account.id = id;
        self.keep_pin(&account, pin)?;
        if let Err(e) = self.secrets.set(&format!("password:{id}"), &password) {
            self.store.remove_account(id)?;
            return Err(e);
        }
        self.start_account(id);
        let engine = self.clone();
        tokio::spawn(async move { engine.find_calendars(account).await });
        self.changed();
        Ok(id)
    }

    /// Adds an account that signs in through the browser; `open` shows the provider's page.
    pub async fn add_oauth_account(
        self: &Arc<Self>,
        mut account: Account,
        open: impl Fn(&str) -> Result<()> + Send + 'static,
    ) -> Result<i64> {
        self.fill(&mut account)?;
        let settings = self.settings();
        let client = oauth::Client { id: settings.microsoft_client, secret: String::new() };
        let email = account.email.clone();
        let tokens =
            blocking(move || oauth::sign_in(Auth::Microsoft, client, &email, &[oauth::MICROSOFT_MAIL, oauth::MICROSOFT_CALENDAR], open))
                .await?;
        account.auth = Auth::Microsoft;
        let id = self.store.add_account(&account)?;
        account.id = id;
        let stored = self.secrets.set(&format!("oauth:{id}"), &serde_json::to_string(&tokens)?);
        let checked = match stored {
            Ok(()) => self.connect(&account).await.map(drop),
            Err(e) => Err(e),
        };
        if let Err(e) = checked {
            self.remove_account(id)?;
            return Err(e);
        }
        self.start_account(id);
        let engine = self.clone();
        tokio::spawn(async move { engine.find_calendars(account).await });
        self.changed();
        Ok(id)
    }

    /// Name, color and signature; the servers are changed by removing and adding the account.
    pub fn update_account(&self, id: i64, name: &str, color: &str, signature: &str) -> Result<()> {
        let mut a = self.store.account(id)?;
        (a.name, a.color, a.signature) = (name.into(), color.into(), signature.into());
        self.store.save_account(&a)?;
        self.changed();
        Ok(())
    }

    pub fn remove_account(&self, id: i64) -> Result<()> {
        if let Some(worker) = lock(&self.workers).remove(&id) {
            worker.tasks.iter().for_each(JoinHandle::abort);
        }
        for name in [format!("password:{id}"), format!("oauth:{id}"), format!("google:{id}")] {
            self.secrets.delete(&name)?;
        }
        lock(&self.tokens).clear();
        self.store.remove_account(id)?;
        self.changed();
        self.emit(Event::CalendarChanged);
        Ok(())
    }

    // ---------- workers ----------

    pub fn start(self: &Arc<Self>) -> Result<()> {
        for account in self.store.accounts()? {
            self.start_account(account.id);
        }
        let engine = self.clone();
        tokio::spawn(async move { engine.clock().await });
        Ok(())
    }

    fn start_account(self: &Arc<Self>, id: i64) {
        let (wake, full) = (Arc::new(Notify::new()), Arc::new(AtomicBool::new(true)));
        let tasks =
            vec![tokio::spawn(self.clone().work(id, wake.clone(), full.clone())), tokio::spawn(self.clone().listen(id, wake.clone()))];
        if let Some(old) = lock(&self.workers).insert(id, Worker { wake, full, tasks }) {
            old.tasks.iter().for_each(JoinHandle::abort);
        }
    }

    fn wake(&self, account: Option<i64>, full: bool) {
        for (id, worker) in lock(&self.workers).iter() {
            if account.is_none_or(|a| a == *id) {
                if full {
                    worker.full.store(true, Ordering::Relaxed);
                }
                worker.wake.notify_one();
            }
        }
    }

    pub fn refresh(&self) {
        self.wake(None, true);
    }

    async fn work(self: Arc<Self>, id: i64, wake: Arc<Notify>, full: Arc<AtomicBool>) {
        let mut pause = 15;
        loop {
            let Ok(account) = self.store.account(id) else { return };
            self.emit(Event::Status { account: id, state: "syncing", error: String::new() });
            let result = match self.connect(&account).await {
                Ok(mut session) => {
                    pause = 15;
                    self.session(&account, &mut session, &wake, &full).await
                }
                Err(e) => Err(e),
            };
            let Err(e) = result;
            self.emit(Event::Status { account: id, state: "error", error: e.0 });
            full.store(true, Ordering::Relaxed);
            // Longer each time, so a wrong password does not get the account locked.
            tokio::select! {
                () = tokio::time::sleep(Duration::from_secs(pause)) => {}
                () = wake.notified() => {}
            }
            pause = (pause * 2).min(600);
        }
    }

    /// Works on one connection until it fails.
    async fn session(
        self: &Arc<Self>,
        account: &Account,
        session: &mut Session,
        wake: &Notify,
        full: &AtomicBool,
    ) -> Result<std::convert::Infallible> {
        let mut next_full = 0;
        loop {
            let touched = self.push(account, session).await?;
            let everything = full.swap(false, Ordering::Relaxed) || now() >= next_full;
            let folders: Vec<(i64, String, String)> = if everything {
                next_full = now() + if session.idle { 300 } else { 60 };
                self.store.set_folders(account.id, &sync::folders(session).await?)?
            } else {
                self.store.folders()?.into_iter().filter(|f| f.account_id == account.id).map(|f| (f.id, f.name, f.role)).collect()
            };
            let mut order: Vec<_> = folders.iter().filter(|f| everything || f.2 == "inbox" || touched.contains(&f.1)).collect();
            order.sort_by_key(|f| (f.2 != "inbox", f.2 == "spam" || f.2 == "trash" || f.2 == "all"));
            for (folder, name, role) in order {
                let found = sync::sync_folder(session, &self.store, account.id, *folder, name, &|| self.changed()).await?;
                if found.changed {
                    self.changed();
                }
                if role == "inbox" && !found.arrived.is_empty() {
                    self.arrived(session, *folder, name, &found.arrived).await?;
                }
            }
            self.emit(Event::Status { account: account.id, state: "ok", error: String::new() });
            self.download(account, session, &folders).await?;

            let op = self.store.next_op_at(account.id)?.map_or(i64::MAX, |at| at.max(now() + 1));
            let wait = (next_full.min(op) - now()).clamp(0, 300) as u64;
            tokio::select! {
                () = tokio::time::sleep(Duration::from_secs(wait)) => {}
                () = wake.notified() => {}
            }
        }
    }

    /// Sends the person's waiting changes. Returns the folders they touched.
    async fn push(self: &Arc<Self>, account: &Account, session: &mut Session) -> Result<Vec<String>> {
        let _turn = self.changing.lock().await;
        self.push_waiting(account, session).await
    }

    async fn push_waiting(self: &Arc<Self>, account: &Account, session: &mut Session) -> Result<Vec<String>> {
        let mut touched = Vec::new();
        for (id, op, attempts) in self.store.due_ops(account.id)? {
            match sync::push_op(session, &op).await {
                Ok(()) => self.store.finish_op(id)?,
                // The server answered "no": retry a few times, then give up and resync.
                Err(e) if attempts >= 3 => {
                    self.store.finish_op(id)?;
                    self.emit(Event::Status {
                        account: account.id,
                        state: "error",
                        error: format!("A change could not be saved on the server: {e}"),
                    });
                }
                Err(e) => {
                    self.store.fail_op(id, &e.0)?;
                    return Err(e);
                }
            }
            touched.push(op.source().0.to_string());
            if let Op::Move { dest, .. } | Op::Copy { dest, .. } = &op {
                touched.push(dest.clone());
            }
        }
        Ok(touched)
    }

    async fn arrived(self: &Arc<Self>, session: &mut Session, folder: i64, name: &str, ids: &[i64]) -> Result<()> {
        let wanted: Vec<(i64, u32)> = self.store.without_raw(folder, 0, 100)?.into_iter().filter(|w| ids.contains(&w.0)).collect();
        sync::fetch_bodies(session, &self.store, name, &wanted).await?;
        self.store.apply_rules(ids)?;
        self.store.rate_new()?;
        if self.settings().notifications {
            let fresh: Vec<(i64, String, String)> = self.store.read(|c| {
                let mut s = c.prepare_cached(
                    "SELECT m.id, CASE WHEN m.from_name = '' THEN m.from_addr ELSE m.from_name END, m.subject
                     FROM messages m JOIN folders f ON f.id = m.folder_id
                     WHERE m.id = ?1 AND f.role = 'inbox' AND m.seen = 0 AND m.silenced = 0 AND m.date > ?2",
                )?;
                let mut out = Vec::new();
                for id in ids {
                    out.extend(s.query_row(params![id, now() - 2 * 86_400], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()?);
                }
                Ok(out)
            })?;
            if fresh.len() > 3 {
                self.emit(Event::NewMail { id: fresh[0].0, from: "Simple Mail".into(), subject: format!("{} new messages", fresh.len()) });
            } else {
                for (id, from, subject) in fresh {
                    self.emit(Event::NewMail { id, from, subject });
                }
            }
        }
        self.changed();
        Ok(())
    }

    /// Fills in whole messages in the background, newest first.
    async fn download(self: &Arc<Self>, account: &Account, session: &mut Session, folders: &[(i64, String, String)]) -> Result<()> {
        let days = self.settings().download_days;
        let since = if days > 0 { now() - days * 86_400 } else { 0 };
        for (folder, name, role) in folders {
            if role == "spam" || role == "trash" {
                continue;
            }
            loop {
                let wanted = self.store.without_raw(*folder, since, 25)?;
                // Changes made meanwhile go first.
                self.push(account, session).await?;
                if wanted.is_empty() || sync::fetch_bodies(session, &self.store, name, &wanted).await? == 0 {
                    break;
                }
                self.changed();
            }
        }
        Ok(())
    }

    /// Waits on the inbox so new mail shows up at once.
    async fn listen(self: Arc<Self>, id: i64, wake: Arc<Notify>) {
        use async_imap::extensions::idle::IdleResponse;
        let mut pause = 30;
        loop {
            let Ok(account) = self.store.account(id) else { return };
            let attempt = async {
                let session = self.connect(&account).await?;
                if !session.idle {
                    return Ok(false);
                }
                let mut imap = session.imap;
                imap.select("INBOX").await?;
                loop {
                    let mut handle = imap.idle();
                    handle.init().await?;
                    let (wait, _interrupt) = handle.wait_with_timeout(Duration::from_secs(20 * 60));
                    let reply = wait.await?;
                    imap = handle.done().await?;
                    if matches!(reply, IdleResponse::NewData(_)) {
                        wake.notify_one();
                    }
                }
                #[allow(unreachable_code)]
                Ok::<bool, Error>(true)
            };
            match attempt.await {
                Ok(false) => return,
                _ => tokio::time::sleep(Duration::from_secs(pause)).await,
            }
            pause = (pause * 2).min(900);
        }
    }

    /// Everything that happens at a time: sending, snoozes, reminders, calendar refreshes.
    async fn clock(self: Arc<Self>) {
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut n = 0u64;
        loop {
            n += 1;
            tick.tick().await;
            self.send_due().await;
            if n % 30 == 5 {
                let woken = self.store.wake_snoozed().unwrap_or_default();
                let nudged = self.store.check_reminders().unwrap_or_default();
                if !woken.is_empty() || !nudged.is_empty() {
                    self.changed();
                    self.wake(None, false);
                }
                if !nudged.is_empty() {
                    self.emit(Event::Reminder {
                        title: "No reply yet".into(),
                        body: "A message you sent is waiting at the top of your inbox.".into(),
                    });
                }
                for o in self.store.due_reminders().unwrap_or_default() {
                    let when = chrono::DateTime::from_timestamp(o.start, 0)
                        .map(|t| t.with_timezone(&chrono::Local).format("%H:%M").to_string())
                        .unwrap_or_default();
                    let body =
                        if o.location.is_empty() { format!("Starts at {when}") } else { format!("Starts at {when}, {}", o.location) };
                    self.emit(Event::Reminder { title: o.summary, body });
                }
            }
            // Ten seconds after start, then every quarter hour.
            if n % 900 == 10 {
                let engine = self.clone();
                tokio::spawn(async move { engine.sync_calendars().await });
            }
            if n % 60 == 20 && self.store.rate_new().unwrap_or(false) {
                self.changed();
            }
            if n % 3600 == 200 && self.store.rate_inbox().unwrap_or(false) {
                self.changed();
            }
            if n % 3600 == 120 {
                let aged = self
                    .store
                    .rules()
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|r| r.enabled && r.conditions.iter().any(|c| c.field == Field::Age));
                for rule in aged {
                    let _ = self.run_aged_rule(&rule);
                }
            }
        }
    }

    // ---------- reading ----------

    /// Adds a folder on the server and shows it at once.
    pub async fn create_folder(self: &Arc<Self>, account: i64, name: &str) -> Result<()> {
        let mut session = self.connect(&self.store.account(account)?).await?;
        sync::create_folder(&mut session, name).await?;
        self.store.set_folders(account, &sync::folders(&mut session).await?)?;
        self.changed();
        self.wake(Some(account), true);
        Ok(())
    }

    /// The person's own folder `id` and those inside it, deepest first.
    fn own_folders(&self, id: i64) -> Result<Vec<Folder>> {
        let all = self.store.folders()?;
        let top = all.iter().find(|f| f.id == id).cloned().ok_or_else(|| Error::new("That folder is gone"))?;
        let inside = format!("{} / ", top.label);
        let mut family: Vec<Folder> =
            all.into_iter().filter(|f| f.account_id == top.account_id && (f.id == id || f.label.starts_with(&inside))).collect();
        if family.iter().any(|f| !f.role.is_empty()) {
            return Err(Error::new("Inbox, Sent, Archive and the other standard folders can't be changed"));
        }
        family.sort_by_key(|f| std::cmp::Reverse(f.name.len()));
        Ok(family)
    }

    /// A connection for changing folders, with every waiting change already on the server.
    async fn folder_session(self: &Arc<Self>, account: &Account) -> Result<Session> {
        let mut session = self.connect(account).await?;
        self.store.hurry_ops(account.id)?;
        self.push_waiting(account, &mut session).await?;
        Ok(session)
    }

    /// Lists the folders again after a change, and drops Undo, which remembers the old names.
    async fn folders_changed(&self, account: i64, session: &mut Session) -> Result<()> {
        lock(&self.undo).clear();
        self.store.set_folders(account, &sync::folders(session).await?)?;
        self.changed();
        self.wake(Some(account), true);
        Ok(())
    }

    pub async fn rename_folder(self: &Arc<Self>, id: i64, name: &str) -> Result<()> {
        let _turn = self.changing.lock().await;
        let family = self.own_folders(id)?;
        let top = family.iter().find(|f| f.id == id).cloned().ok_or_else(|| Error::new("That folder is gone"))?;
        let account = self.store.account(top.account_id)?;
        let mut session = self.folder_session(&account).await?;
        let new = sync::rename_folder(&mut session, &top.name, name).await?;
        let renames: Vec<(i64, String)> =
            family.iter().filter_map(|f| Some((f.id, format!("{new}{}", f.name.strip_prefix(&top.name)?)))).collect();
        self.store.rename_folders(&renames)?;
        self.folders_changed(account.id, &mut session).await?;
        let now = self.store.folders()?;
        let changes: Vec<_> = family
            .into_iter()
            .filter_map(|old| Some((old.name, old.label, Some(now.iter().find(|f| f.id == old.id)?.label.clone()))))
            .collect();
        self.store.rules_follow_folders(account.id, &changes)?;
        Ok(())
    }

    /// Deletes a folder and those inside it; their mail goes to Trash (Gmail keeps it in All
    /// Mail). Returns how many rules that filed into them were turned off.
    pub async fn delete_folder(self: &Arc<Self>, id: i64) -> Result<usize> {
        let _turn = self.changing.lock().await;
        let family = self.own_folders(id)?;
        let account = self.store.account(family[0].account_id)?;
        let mut session = self.folder_session(&account).await?;
        let gmail = matches!(account.imap.host.to_ascii_lowercase().as_str(), "imap.gmail.com" | "imap.googlemail.com");
        let trash = match self.store.folders()?.into_iter().find(|f| f.account_id == account.id && f.role == "trash") {
            _ if gmail => None,
            Some(trash) => Some(trash.name),
            // Somewhere to put the mail: it is never destroyed along with its folder.
            None => {
                sync::create_folder(&mut session, "Trash").await?;
                Some("Trash".to_string())
            }
        };
        let names: Vec<String> = family.iter().map(|f| f.name.clone()).collect();
        sync::delete_folders(&mut session, &names, trash.as_deref()).await?;
        self.folders_changed(account.id, &mut session).await?;
        let changes: Vec<_> = family.into_iter().map(|f| (f.name, f.label, None)).collect();
        self.store.rules_follow_folders(account.id, &changes)
    }

    pub fn folders(&self) -> Result<Vec<Folder>> {
        self.store.folders()
    }

    pub fn list(&self, view: &str, account: Option<i64>, query: &str, filter: &str, limit: usize) -> Result<Vec<Row>> {
        if query.trim().is_empty() {
            self.store.list(view, account, filter, limit)
        } else {
            self.store.search(&format!("{query} {filter}"), account, limit)
        }
    }

    pub fn thread(&self, id: i64) -> Result<Vec<Head>> {
        self.store.thread(id)
    }

    /// The stored message, downloading it first if need be.
    async fn raw(self: &Arc<Self>, id: i64) -> Result<Vec<u8>> {
        if let Some(raw) = self.store.raw(id)? {
            return Ok(raw);
        }
        let (account, folder, uid): (i64, String, Option<u32>) = self.store.read(|c| {
            Ok(c.query_row(
                "SELECT m.account_id, f.name, m.uid FROM messages m JOIN folders f ON f.id = m.folder_id WHERE m.id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, Option<i64>>(2)?.map(|u| u as u32))),
            )?)
        })?;
        let uid = uid.ok_or_else(|| Error::new("This message is still being moved. Try again in a moment"))?;
        let account = self.store.account(account)?;
        let mut reading = self.reading.lock().await;
        // A kept connection may have gone stale; then one new one.
        for fresh in [false, true] {
            if fresh || !reading.contains_key(&account.id) {
                reading.insert(account.id, self.connect(&account).await?);
            }
            if let Some(session) = reading.get_mut(&account.id) {
                match sync::fetch_bodies(session, &self.store, &folder, &[(id, uid)]).await {
                    Ok(_) => break,
                    Err(e) if fresh => return Err(e),
                    Err(_) => {}
                }
            }
        }
        self.store.raw(id)?.ok_or_else(|| Error::new("The server no longer has this message"))
    }

    /// `images`: load remote pictures this time. `proxy` is the address the window fetches them from.
    pub async fn message(self: &Arc<Self>, id: i64, dark: bool, images: bool, proxy: &str) -> Result<Message> {
        let raw = self.raw(id).await?;
        let settings = self.settings();
        let sender: String =
            self.store.read(|c| Ok(c.query_row("SELECT lower(from_addr) FROM messages WHERE id = ?1", [id], |r| r.get(0))?))?;
        let load = images || settings.images || settings.image_senders.iter().any(|s| s.eq_ignore_ascii_case(&sender));
        let body = content::render(&raw, &content::View { dark, image_proxy: load.then_some(proxy) });
        let event = body.invite.as_deref().and_then(|ics| ical::parse(ics).into_iter().next()).map(|e| Invite {
            summary: e.summary,
            location: e.location,
            start: e.start,
            end: e.end,
            all_day: e.all_day,
            organizer: e.organizer,
            attendees: e.attendees,
            cancelled: e.cancelled,
        });
        Ok(Message { body, event })
    }

    /// Writes one attachment into `folder` without overwriting anything, and returns where.
    pub async fn save_attachment(self: &Arc<Self>, id: i64, index: usize, folder: &Path) -> Result<PathBuf> {
        let raw = self.raw(id).await?;
        let (name, bytes) = content::attachment(&raw, index).ok_or_else(|| Error::new("That attachment is not there"))?;
        std::fs::create_dir_all(folder)?;
        let (stem, ext) = name.rsplit_once('.').map_or((name.clone(), String::new()), |(s, e)| (s.to_string(), format!(".{e}")));
        for n in 1..1000 {
            let path = folder.join(if n == 1 { name.clone() } else { format!("{stem} ({n}){ext}") });
            match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(mut file) => {
                    std::io::Write::write_all(&mut file, &bytes)?;
                    return Ok(path);
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e.into()),
            }
        }
        Err(Error::new("There are too many files with that name"))
    }

    /// Attachments of a message, ready to be sent on.
    pub async fn forwarded(self: &Arc<Self>, id: i64) -> Result<Vec<send::Attach>> {
        let raw = self.raw(id).await?;
        let body = content::render(&raw, &content::View { dark: false, image_proxy: None });
        Ok(body
            .attachments
            .iter()
            .filter_map(|a| {
                content::attachment(&raw, a.index).map(|(name, bytes)| send::Attach {
                    name,
                    mime: a.mime.clone(),
                    data: BASE64.encode(bytes),
                })
            })
            .collect())
    }

    // ---------- acting ----------

    fn remember(&self, undo: Undo) {
        if undo.count() == 0 {
            return;
        }
        let mut stack = lock(&self.undo);
        stack.push(undo);
        if stack.len() > 50 {
            stack.remove(0);
        }
    }

    pub fn act(&self, ids: &[i64], action: &Action) -> Result<usize> {
        let undo = self.store.act(ids, action)?;
        let n = undo.count();
        self.remember(undo);
        self.changed();
        self.wake(None, false);
        Ok(n)
    }

    pub fn undo(&self) -> Result<bool> {
        let Some(undo) = lock(&self.undo).pop() else { return Ok(false) };
        self.store.undo(undo)?;
        self.changed();
        self.wake(None, false);
        Ok(true)
    }

    pub fn opened(&self, id: i64) -> Result<()> {
        self.store.opened(id)?;
        self.changed();
        self.wake(None, false);
        Ok(())
    }

    /// Unsubscribes at once when the sender supports it; otherwise returns the address to open
    /// or write to.
    pub async fn unsubscribe(self: &Arc<Self>, id: i64) -> Result<Option<String>> {
        let stored: String = self.store.read(|c| Ok(c.query_row("SELECT unsubscribe FROM messages WHERE id = ?1", [id], |r| r.get(0))?))?;
        let u: Unsubscribe = serde_json::from_str(&stored).map_err(|_| Error::new("This message has no unsubscribe address"))?;
        if u.one_click
            && let Some(url) = u.url.clone()
        {
            blocking(move || net::fetch_public(&url, Some("List-Unsubscribe=One-Click"), 1 << 20).map(drop)).await?;
            return Ok(None);
        }
        Ok(u.url.or(u.mailto))
    }

    // ---------- writing ----------

    pub fn save_draft(&self, draft: &Draft) -> Result<i64> {
        let data = serde_json::to_string(draft)?;
        let id = self.store.write(|c| match draft.id {
            Some(id) => {
                c.execute("UPDATE drafts SET data = ?2, updated = ?3 WHERE id = ?1", params![id, data, now()])?;
                Ok(id)
            }
            None => {
                c.execute("INSERT INTO drafts(data, updated) VALUES (?1, ?2)", params![data, now()])?;
                Ok(c.last_insert_rowid())
            }
        })?;
        self.changed();
        Ok(id)
    }

    pub fn drafts(&self) -> Result<Vec<Draft>> {
        self.store.read(|c| {
            let mut out = Vec::new();
            let mut s = c.prepare_cached("SELECT id, data FROM drafts ORDER BY updated DESC")?;
            for row in s.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))? {
                let (id, data) = row?;
                let mut d: Draft = serde_json::from_str(&data)?;
                d.id = Some(id);
                out.push(d);
            }
            Ok(out)
        })
    }

    pub fn delete_draft(&self, id: i64) -> Result<()> {
        self.store.write(|c| {
            c.execute("DELETE FROM drafts WHERE id = ?1", [id])?;
            Ok(())
        })?;
        self.changed();
        Ok(())
    }

    /// Queues a message: after the undo delay, or at `at`.
    pub fn send(&self, draft: &Draft, at: Option<i64>) -> Result<i64> {
        let account = self.store.account(draft.account_id)?;
        // Refuse now what would fail later.
        send::build(&account, draft)?;
        let at = at.unwrap_or_else(|| now() + self.settings().undo_send_seconds.clamp(0, 60));
        let id = self.store.write(|c| {
            c.execute(
                "INSERT INTO outbox(account_id, data, send_at) VALUES (?1, ?2, ?3)",
                params![draft.account_id, serde_json::to_string(draft)?, at],
            )?;
            let id = c.last_insert_rowid();
            if let Some(d) = draft.id {
                c.execute("DELETE FROM drafts WHERE id = ?1", [d])?;
            }
            Ok(id)
        })?;
        self.changed();
        Ok(id)
    }

    pub fn outbox(&self) -> Result<Vec<Outgoing>> {
        self.store.read(|c| {
            let mut out = Vec::new();
            let mut s = c.prepare_cached("SELECT id, data, send_at, error FROM outbox ORDER BY send_at")?;
            for row in
                s.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?, r.get::<_, String>(3)?)))?
            {
                let (id, data, send_at, error) = row?;
                let d: Draft = serde_json::from_str(&data)?;
                out.push(Outgoing { id, to: d.to, subject: d.subject, send_at: if send_at >= SENDING - 1 { 0 } else { send_at }, error });
            }
            Ok(out)
        })
    }

    /// Takes a message back out of the outbox, as a draft to edit.
    pub fn unsend(&self, id: i64) -> Result<Draft> {
        let data: String = self.store.write(|c| {
            let data = c
                .query_row("SELECT data FROM outbox WHERE id = ?1 AND send_at != ?2", params![id, SENDING], |r| r.get(0))
                .optional()?
                .ok_or_else(|| Error::new("Too late: the message has been sent"))?;
            c.execute("DELETE FROM outbox WHERE id = ?1", [id])?;
            Ok(data)
        })?;
        let mut draft: Draft = serde_json::from_str(&data)?;
        draft.id = None;
        draft.id = Some(self.save_draft(&draft)?);
        Ok(draft)
    }

    async fn send_due(self: &Arc<Self>) {
        let due: Option<(i64, String, i64)> = self
            .store
            .write(|c| {
                let found: Option<(i64, String, i64)> = c
                    .query_row("SELECT id, data, attempts FROM outbox WHERE send_at <= ?1 ORDER BY send_at LIMIT 1", [now()], |r| {
                        Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                    })
                    .optional()?;
                if let Some((id, ..)) = &found {
                    c.execute("UPDATE outbox SET send_at = ?2 WHERE id = ?1", params![id, SENDING])?;
                }
                Ok(found)
            })
            .unwrap_or_default();
        let Some((id, data, attempts)) = due else { return };
        if let Err(e) = self.send_one(id, &data).await {
            // Five tries, further apart each time; then it waits for the person.
            let next = if attempts >= 4 { SENDING - 1 } else { now() + 60 * (attempts + 1) };
            let _ = self.store.write(|c| {
                c.execute("UPDATE outbox SET send_at = ?2, attempts = attempts + 1, error = ?3 WHERE id = ?1", params![id, next, e.0])?;
                Ok(())
            });
        }
        self.changed();
    }

    async fn send_one(self: &Arc<Self>, id: i64, data: &str) -> Result<()> {
        let draft: Draft = serde_json::from_str(data)?;
        let account = self.store.account(draft.account_id)?;
        let built = send::build(&account, &draft)?;
        let secret = self.secret(&account).await?;
        send::deliver(&account, &secret, self.pin(&account).as_deref(), &built).await?;
        // Gone: nothing after this may cause a second copy.
        self.store.write(|c| {
            c.execute("DELETE FROM outbox WHERE id = ?1", [id])?;
            for (name, address) in &built.recipients {
                c.execute(
                    "INSERT INTO contacts VALUES (?1, ?2, 5, ?3) ON CONFLICT(addr) DO UPDATE SET weight = weight + 5, seen = ?3, name = CASE WHEN ?2 = '' THEN name ELSE ?2 END",
                    params![address.to_lowercase(), name, now()],
                )?;
            }
            if let Some(days) = draft.remind_days.filter(|d| *d > 0) {
                c.execute("INSERT INTO reminders(account_id, message_id, due) VALUES (?1, ?2, ?3)", params![account.id, built.message_id, now() + i64::from(days) * 86_400])?;
            }
            Ok(())
        })?;
        if let Some(original) = draft.reply_to_id {
            self.answered(original)?;
        }
        if !account.saves_sent
            && let Some(sent) = self.store.folders()?.into_iter().find(|f| f.account_id == account.id && f.role == "sent")
        {
            let mut session = self.connect(&account).await?;
            sync::append(&mut session, &sent.name, &built.raw).await?;
        }
        self.wake(Some(account.id), true);
        Ok(())
    }

    fn answered(&self, id: i64) -> Result<()> {
        self.store.write(|c| {
            let found: Option<(i64, String, Option<i64>)> = c
                .query_row(
                    "SELECT m.account_id, f.name, m.uid FROM messages m JOIN folders f ON f.id = m.folder_id WHERE m.id = ?1",
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;
            c.execute("UPDATE messages SET answered = 1, nudge = 0 WHERE id = ?1", [id])?;
            if let Some((account, folder, Some(uid))) = found {
                let op = Op::Flags { folder, uid: uid as u32, flag: "\\Answered".into(), on: true };
                c.execute(
                    "INSERT INTO ops(account_id, data, after) VALUES (?1, ?2, ?3)",
                    params![account, serde_json::to_string(&op)?, now()],
                )?;
            }
            Ok(())
        })
    }

    // ---------- rules ----------

    /// For rules that wait for mail to grow old. Nobody asked for it just now, so Undo skips it.
    fn run_aged_rule(&self, rule: &Rule) -> Result<()> {
        let matched = self.store.matching(rule, &self.store.inbox_ids(None)?)?;
        self.store.run_rule(rule, &matched)?;
        if !matched.is_empty() {
            self.changed();
            self.wake(None, false);
        }
        Ok(())
    }

    /// How many inbox messages the rule would touch, and the first few of them.
    pub fn preview_rule(&self, rule: &Rule) -> Result<(usize, Vec<Head>)> {
        let matched = self.store.matching(rule, &self.store.inbox_ids(None)?)?;
        let mut first = Vec::new();
        for &id in matched.iter().take(8) {
            first.extend(self.store.thread(id)?.into_iter().find(|h| h.id == id));
        }
        Ok((matched.len(), first))
    }

    /// Runs the rules `ids` over the inbox, or one account's; with `dry`, only counts.
    pub fn run_rules(&self, ids: &[i64], account: Option<i64>, dry: bool) -> Result<Ran> {
        let rules: Vec<Rule> = self.store.rules()?.into_iter().filter(|r| ids.contains(&r.id)).collect();
        let (ran, undo) = self.store.run_rules(&rules, &self.store.inbox_ids(account)?, dry)?;
        if !dry && ran.total > 0 {
            self.remember(undo);
            self.changed();
            self.wake(None, false);
        }
        Ok(ran)
    }

    pub fn analyze(&self, account: Option<i64>) -> Result<Analysis> {
        self.store.analyze(account)
    }

    pub fn report(&self, account: Option<i64>, days: Option<u32>) -> Result<Vec<Item>> {
        self.store.report(account, days)
    }

    pub fn set_importance(&self, addr: &str, important: Option<bool>) -> Result<()> {
        self.store.set_importance(addr, important)?;
        self.changed();
        Ok(())
    }

    // ---------- calendars ----------

    async fn graph_token(self: &Arc<Self>, account: i64) -> Result<String> {
        self.access_token(format!("oauth:{account}"), Auth::Microsoft, oauth::MICROSOFT_CALENDAR).await
    }

    async fn dav_login(self: &Arc<Self>, c: &Calendar) -> Result<dav::Login> {
        let Some(account) = c.account_id else {
            let stored = self.secrets.get(&format!("calendar:{}", c.url))?.ok_or_else(|| Error::new("The calendar password is missing"))?;
            let (user, password): (String, String) = serde_json::from_str(&stored)?;
            return Ok(dav::Login::Basic { user, password });
        };
        let account = self.store.account(account)?;
        if account.provider == "google" {
            return Ok(dav::Login::Bearer(
                self.access_token(format!("google:{}", account.id), Auth::Google, oauth::GOOGLE_CALENDAR).await?,
            ));
        }
        let password = self.secret(&account).await?.0;
        Ok(dav::Login::Basic { user: account.username, password })
    }

    /// Looks for the calendars that come with a new account.
    async fn find_calendars(self: Arc<Self>, account: Account) {
        let found = async {
            if account.auth == Auth::Microsoft {
                let token = self.graph_token(account.id).await?;
                for (id, name, color, readonly) in blocking(move || graph::calendars(&token)).await? {
                    self.store.add_calendar(Some(account.id), "graph", &id, &name, &color, readonly)?;
                }
            } else if let Some(url) = account::caldav_url(&account.provider) {
                let login = dav::Login::Basic { user: account.username.clone(), password: self.secret(&account).await?.0 };
                for c in blocking(move || dav::discover(url, &login)).await? {
                    self.store.add_calendar(Some(account.id), "dav", &c.url, &c.name, &c.color, c.readonly)?;
                }
            }
            Ok::<_, Error>(())
        };
        // No calendar service is not an error worth showing; Settings can add one by hand.
        if found.await.is_ok() {
            self.sync_calendars().await;
        }
    }

    /// Signs in to Google for two-way calendar access on a Gmail account.
    pub async fn connect_google_calendar(
        self: &Arc<Self>,
        account: i64,
        open: impl Fn(&str) -> Result<()> + Send + 'static,
    ) -> Result<usize> {
        let account = self.store.account(account)?;
        let settings = self.settings();
        let client = oauth::Client { id: settings.google_client, secret: settings.google_secret };
        let email = account.email.clone();
        let tokens = blocking(move || oauth::sign_in(Auth::Google, client, &email, &[oauth::GOOGLE_CALENDAR], open)).await?;
        self.secrets.set(&format!("google:{}", account.id), &serde_json::to_string(&tokens)?)?;
        let token = self.access_token(format!("google:{}", account.id), Auth::Google, oauth::GOOGLE_CALENDAR).await?;
        let start = format!("https://apidata.googleusercontent.com/caldav/v2/{}/user", account.email);
        let primary = format!("https://apidata.googleusercontent.com/caldav/v2/{}/events/", account.email);
        let found = blocking(move || Ok(dav::discover(&start, &dav::Login::Bearer(token)).unwrap_or_default())).await?;
        let found = if found.is_empty() {
            vec![dav::Found { url: primary, name: account.email.clone(), color: String::new(), readonly: false }]
        } else {
            found
        };
        for c in &found {
            self.store.add_calendar(Some(account.id), "dav", &c.url, &c.name, &c.color, c.readonly)?;
        }
        self.sync_calendars().await;
        Ok(found.len())
    }

    /// A calendar on this computer only.
    pub fn add_local_calendar(&self, name: &str) -> Result<()> {
        self.store.add_calendar(None, "local", &crate::random_hex::<8>()?, name, "", false)?;
        self.emit(Event::CalendarChanged);
        Ok(())
    }

    /// A read-only calendar from an iCalendar address (Google's "secret address", holidays).
    pub async fn subscribe_calendar(self: &Arc<Self>, url: String, name: String) -> Result<()> {
        let address = url.clone();
        let events = blocking(move || calendar::subscription(&address)).await?;
        let id = self.store.add_calendar(None, "ics", &url, &name, "", true)?;
        self.store.set_events(id, &events)?;
        self.store.calendar_synced(id, "")?;
        self.emit(Event::CalendarChanged);
        Ok(())
    }

    /// CalDAV calendars from a server that is not one of the mail accounts.
    pub async fn add_dav_calendars(self: &Arc<Self>, url: String, user: String, password: String) -> Result<usize> {
        let login = dav::Login::Basic { user: user.clone(), password: password.clone() };
        let found = blocking(move || dav::discover(&url, &login)).await?;
        for c in &found {
            self.secrets.set(&format!("calendar:{}", c.url), &serde_json::to_string(&(&user, &password))?)?;
            self.store.add_calendar(None, "dav", &c.url, &c.name, &c.color, c.readonly)?;
        }
        self.sync_calendars().await;
        Ok(found.len())
    }

    pub fn remove_calendar(&self, id: i64) -> Result<()> {
        let c = self.store.calendar(id)?;
        if c.account_id.is_none() && c.kind == "dav" {
            self.secrets.delete(&format!("calendar:{}", c.url))?;
        }
        self.store.remove_calendar(id)?;
        self.emit(Event::CalendarChanged);
        Ok(())
    }

    async fn sync_calendar(self: &Arc<Self>, c: &Calendar) -> Result<()> {
        let (from, to) = calendar::window();
        let url = c.url.clone();
        let events = match c.kind.as_str() {
            "dav" => {
                let login = self.dav_login(c).await?;
                blocking(move || dav::events(&url, &login, from, to)).await?
            }
            "graph" => {
                let token = self.graph_token(c.account_id.unwrap_or_default()).await?;
                blocking(move || Ok(graph::events(&token, &url, from, to)?.into_iter().map(|(id, ics)| (id, String::new(), ics)).collect()))
                    .await?
            }
            "ics" => blocking(move || calendar::subscription(&url)).await?,
            _ => return Ok(()),
        };
        self.store.set_events(c.id, &events)
    }

    pub async fn sync_calendars(self: &Arc<Self>) {
        for c in self.store.calendars().unwrap_or_default().into_iter().filter(|c| c.enabled && c.kind != "local") {
            let result = self.sync_calendar(&c).await;
            let _ = self.store.calendar_synced(c.id, &result.err().map(|e| e.0).unwrap_or_default());
            self.emit(Event::CalendarChanged);
        }
    }

    pub async fn save_event(self: &Arc<Self>, input: calendar::Input) -> Result<()> {
        let c = self.store.calendar(input.calendar)?;
        if c.readonly {
            return Err(Error::new("That calendar is read-only"));
        }
        if input.summary.trim().is_empty() {
            return Err(Error::new("Give the event a title"));
        }
        let existing = input.event.map(|id| self.store.event(id)).transpose()?;
        if existing.as_ref().is_some_and(|e| e.calendar != c.id) {
            return Err(Error::new("Events can't be moved between calendars. Delete and create it again"));
        }
        let organizer = c.account_id.map(|a| self.store.account(a)).transpose()?.map(|a| a.email).unwrap_or_default();
        let events = calendar::edited(existing.as_ref().map_or("", |e| &e.ics), &input, &organizer);
        match c.kind.as_str() {
            "local" => {
                let href = existing.map_or_else(|| events[0].uid.clone(), |e| e.href);
                self.store.put_event(c.id, &href, "", &ical::write(&events))?;
            }
            "dav" => {
                let (href, etag) = match existing {
                    Some(e) => (e.href, e.etag),
                    None => (format!("{}/{}.ics", c.url.trim_end_matches('/'), crate::random_hex::<16>()?), String::new()),
                };
                let ics = ical::write(&events);
                let login = self.dav_login(&c).await?;
                blocking(move || dav::put(&href, &etag, &ics, &login)).await?;
                self.sync_calendar(&c).await?;
            }
            "graph" => {
                let token = self.graph_token(c.account_id.unwrap_or_default()).await?;
                let calendar = c.url.clone();
                let mut event = events.into_iter().next().ok_or_else(|| Error::new("Nothing to save"))?;
                // Microsoft instances are edited one at a time.
                (event.start, event.end) = (input.start, input.end);
                blocking(move || match existing {
                    Some(e) => {
                        event.rrule.clear();
                        graph::update(&token, &e.href, &event)
                    }
                    None => graph::create(&token, &calendar, &event),
                })
                .await?;
                self.sync_calendar(&c).await?;
            }
            _ => return Err(Error::new("That calendar is read-only")),
        }
        self.emit(Event::CalendarChanged);
        Ok(())
    }

    /// `original` set: only that instance of a repeating event.
    pub async fn delete_event(self: &Arc<Self>, id: i64, original: Option<i64>) -> Result<()> {
        let stored = self.store.event(id)?;
        let c = self.store.calendar(stored.calendar)?;
        if c.readonly {
            return Err(Error::new("That calendar is read-only"));
        }
        let rest = original.map(|at| ical::write(&calendar::without_instance(&stored.ics, at)));
        match c.kind.as_str() {
            "local" => match rest {
                Some(ics) => self.store.put_event(c.id, &stored.href, "", &ics)?,
                None => self.store.delete_event_row(id)?,
            },
            "dav" => {
                let login = self.dav_login(&c).await?;
                blocking(move || match rest {
                    Some(ics) => dav::put(&stored.href, &stored.etag, &ics, &login).map(drop),
                    None => dav::delete(&stored.href, &stored.etag, &login),
                })
                .await?;
                self.sync_calendar(&c).await?;
            }
            "graph" => {
                let token = self.graph_token(c.account_id.unwrap_or_default()).await?;
                blocking(move || graph::delete(&token, &stored.href)).await?;
                self.sync_calendar(&c).await?;
            }
            _ => return Err(Error::new("That calendar is read-only")),
        }
        self.emit(Event::CalendarChanged);
        Ok(())
    }

    /// Answers the invitation in a message (`ACCEPTED`, `TENTATIVE`, `DECLINED`) and, if going,
    /// adds it to a calendar kept here or on a CalDAV server.
    pub async fn respond(self: &Arc<Self>, id: i64, status: &str, calendar: Option<i64>) -> Result<()> {
        let word = match status {
            "ACCEPTED" => "Accepted",
            "TENTATIVE" => "Tentative",
            "DECLINED" => "Declined",
            _ => return Err(Error::new("Unknown answer")),
        };
        let raw = self.raw(id).await?;
        let ics = content::render(&raw, &content::View { dark: false, image_proxy: None })
            .invite
            .ok_or_else(|| Error::new("There is no invitation here"))?;
        let events = ical::parse(&ics);
        let event = events.first().ok_or_else(|| Error::new("The invitation could not be read"))?;
        let account: i64 = self.store.read(|c| Ok(c.query_row("SELECT account_id FROM messages WHERE id = ?1", [id], |r| r.get(0))?))?;
        let account = self.store.account(account)?;
        if event.organizer.contains('@') && !event.organizer.eq_ignore_ascii_case(&account.email) {
            let subject = format!("{word}: {}", event.summary);
            let draft = Draft {
                account_id: account.id,
                to: event.organizer.clone(),
                text: subject.clone(),
                subject,
                calendar: Some(ical::reply(event, &account.email, status)),
                ..Default::default()
            };
            self.send(&draft, Some(now()))?;
        }
        if status != "DECLINED"
            && let Some(calendar) = calendar
        {
            let c = self.store.calendar(calendar)?;
            let ics = ical::write(&events);
            match c.kind.as_str() {
                "local" => self.store.put_event(c.id, &event.uid, "", &ics)?,
                "dav" if !c.readonly => {
                    let href = format!(
                        "{}/{}.ics",
                        c.url.trim_end_matches('/'),
                        hex::encode(<sha2::Sha256 as sha2::Digest>::digest(event.uid.as_bytes()))
                    );
                    let login = self.dav_login(&c).await?;
                    // Already there (the provider added it): that is fine.
                    let _ = blocking(move || dav::put(&href, "", &ics, &login)).await;
                    self.sync_calendar(&c).await?;
                }
                _ => {}
            }
            self.emit(Event::CalendarChanged);
        }
        Ok(())
    }
}
