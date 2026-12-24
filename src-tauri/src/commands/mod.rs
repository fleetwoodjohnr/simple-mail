//! Everything the window may ask for. The list in build.rs is the allow-list.

pub mod update;

use std::sync::{Arc, Mutex};

use serde::Serialize;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_opener::OpenerExt;

use simple_mail_core::account;
use simple_mail_core::calendar::{self, Calendar, Occurrence};
use simple_mail_core::engine::{Engine, Message, Outgoing, Settings};
use simple_mail_core::insight::Item;
use simple_mail_core::model::{Account, Folder, Row, Tag};
use simple_mail_core::rules::{Ran, Rule};
use simple_mail_core::send::{Attach, Draft};
use simple_mail_core::store::{Action, Head};
use simple_mail_core::suggest::Analysis;

use crate::shell;

pub struct App {
    pub engine: Arc<Engine>,
    /// A mailto: link waiting for the window to be ready.
    pub pending: Mutex<Option<String>>,
    pub updates: Mutex<update::Updates>,
}

/// A message for the person.
#[derive(Debug, Serialize)]
pub struct CmdError {
    pub code: &'static str,
    pub message: String,
}

impl CmdError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        CmdError { code, message: message.into() }
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new("invalid", message)
    }
}

impl From<simple_mail_core::Error> for CmdError {
    fn from(e: simple_mail_core::Error) -> Self {
        CmdError::new("failed", e.0)
    }
}

impl From<std::io::Error> for CmdError {
    fn from(e: std::io::Error) -> Self {
        simple_mail_core::Error::from(e).into()
    }
}

impl From<tauri::Error> for CmdError {
    fn from(e: tauri::Error) -> Self {
        CmdError::new("internal", e.to_string())
    }
}

pub type CmdResult<T> = Result<T, CmdError>;

/// Runs slow work off the interface threads.
pub async fn blocking<T: Send + 'static>(f: impl FnOnce() -> CmdResult<T> + Send + 'static) -> CmdResult<T> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|_| CmdError::new("internal", "The operation stopped unexpectedly"))?
}

/// Opens a web or mail address in the person's browser. Nothing else: no files, no programs.
fn open_external(app: &AppHandle, address: &str) -> CmdResult<()> {
    let lower = address.to_ascii_lowercase();
    if !(lower.starts_with("https://") || lower.starts_with("http://") || lower.starts_with("mailto:"))
        || address.contains(['\n', '\r', ' '])
    {
        return Err(CmdError::invalid("Only web and mail addresses can be opened"));
    }
    app.opener().open_url(address, None::<&str>).map_err(|e| CmdError::new("failed", format!("Couldn't open the browser: {e}")))
}

/// Shows the provider's sign-in page.
fn browser(app: AppHandle) -> impl Fn(&str) -> simple_mail_core::Result<()> + Send + 'static {
    move |url| open_external(&app, url).map_err(|e| simple_mail_core::Error::new(e.message))
}

#[derive(Serialize)]
pub struct Startup {
    version: &'static str,
    accounts: Vec<Account>,
    settings: Settings,
    keyring: bool,
    autostart: bool,
    compose: Option<String>,
}

#[tauri::command]
pub fn startup(app: AppHandle, state: State<App>) -> CmdResult<Startup> {
    Ok(Startup {
        version: update::VERSION,
        accounts: state.engine.store.accounts()?,
        settings: state.engine.settings(),
        keyring: state.engine.secrets_in_keyring(),
        autostart: shell::autostart_enabled(&app),
        compose: state.pending.lock().unwrap_or_else(|e| e.into_inner()).take(),
    })
}

#[tauri::command]
pub fn quit(app: AppHandle) {
    app.exit(0);
}

#[tauri::command]
pub fn accounts(state: State<App>) -> CmdResult<Vec<Account>> {
    Ok(state.engine.store.accounts()?)
}

/// The servers for an address, to show before the password is asked for.
#[tauri::command]
pub async fn discover(email: String, provider: String) -> CmdResult<Account> {
    blocking(move || match account::preset(&provider, &email) {
        Some(found) => Ok(found),
        None => Ok(account::discover(&email)?),
    })
    .await
}

#[tauri::command]
pub async fn add_account(state: State<'_, App>, account: Account, password: String) -> CmdResult<i64> {
    Ok(state.engine.add_account(account, password).await?)
}

#[tauri::command]
pub async fn add_oauth_account(app: AppHandle, state: State<'_, App>, account: Account) -> CmdResult<i64> {
    Ok(state.engine.add_oauth_account(account, browser(app.clone())).await?)
}

#[tauri::command]
pub fn update_account(state: State<App>, id: i64, name: String, color: String, signature: String) -> CmdResult<()> {
    Ok(state.engine.update_account(id, &name, &color, &signature)?)
}

// Async so that stopping the account's tasks never blocks the window.
#[tauri::command]
pub async fn remove_account(state: State<'_, App>, id: i64) -> CmdResult<()> {
    Ok(state.engine.remove_account(id)?)
}

#[tauri::command]
pub async fn create_folder(state: State<'_, App>, account: i64, name: String) -> CmdResult<()> {
    Ok(state.engine.create_folder(account, &name).await?)
}

#[tauri::command]
pub async fn rename_folder(state: State<'_, App>, id: i64, name: String) -> CmdResult<()> {
    Ok(state.engine.rename_folder(id, &name).await?)
}

#[tauri::command]
pub async fn delete_folder(state: State<'_, App>, id: i64) -> CmdResult<usize> {
    Ok(state.engine.delete_folder(id).await?)
}

#[tauri::command]
pub async fn tags(state: State<'_, App>) -> CmdResult<Vec<Tag>> {
    Ok(state.engine.store.tags()?)
}

#[tauri::command]
pub async fn create_tag(state: State<'_, App>, name: String) -> CmdResult<String> {
    Ok(state.engine.store.create_tag(&name)?)
}

#[tauri::command]
pub async fn set_tag_color(state: State<'_, App>, name: String, color: String) -> CmdResult<()> {
    Ok(state.engine.store.set_tag_color(&name, &color)?)
}

#[tauri::command]
pub async fn rename_tag(state: State<'_, App>, name: String, to: String) -> CmdResult<()> {
    Ok(state.engine.store.rename_tag(&name, &to)?)
}

#[tauri::command]
pub async fn delete_tag(state: State<'_, App>, name: String) -> CmdResult<usize> {
    Ok(state.engine.store.delete_tag(&name)?)
}

#[tauri::command]
pub async fn folders(state: State<'_, App>) -> CmdResult<Vec<Folder>> {
    Ok(state.engine.folders()?)
}

#[tauri::command]
pub async fn list(
    state: State<'_, App>,
    view: String,
    account: Option<i64>,
    query: String,
    filter: String,
    limit: usize,
) -> CmdResult<Vec<Row>> {
    Ok(state.engine.list(&view, account, &query, &filter, limit.min(20_000))?)
}

#[tauri::command]
pub async fn thread(state: State<'_, App>, id: i64) -> CmdResult<Vec<Head>> {
    Ok(state.engine.thread(id)?)
}

#[tauri::command]
pub async fn message(state: State<'_, App>, id: i64, dark: bool, images: bool, proxy: String) -> CmdResult<Message> {
    // The window names its own picture protocol; nothing else is accepted.
    if !(proxy.starts_with("sm://localhost/") || proxy.starts_with("http://sm.localhost/")) {
        return Err(CmdError::invalid("Unexpected picture address"));
    }
    Ok(state.engine.message(id, dark, images, &proxy).await?)
}

/// Saves into Downloads and shows the file there. Attachments are never opened by the app.
#[tauri::command]
pub async fn save_attachment(app: AppHandle, state: State<'_, App>, id: i64, index: usize) -> CmdResult<String> {
    // Minimal desktops have no configured Downloads folder.
    let folder = app.path().download_dir().or_else(|_| app.path().home_dir().map(|home| home.join("Downloads")))?;
    let path = state.engine.save_attachment(id, index, &folder).await?;
    let _ = app.opener().reveal_item_in_dir(&path);
    Ok(path.display().to_string())
}

#[tauri::command]
pub async fn act(state: State<'_, App>, ids: Vec<i64>, action: Action) -> CmdResult<usize> {
    Ok(state.engine.act(&ids, &action)?)
}

#[tauri::command]
pub async fn undo(state: State<'_, App>) -> CmdResult<bool> {
    Ok(state.engine.undo()?)
}

#[tauri::command]
pub async fn opened(state: State<'_, App>, id: i64) -> CmdResult<()> {
    Ok(state.engine.opened(id)?)
}

/// `None` when done; otherwise the page or address the person has to use.
#[tauri::command]
pub async fn unsubscribe(app: AppHandle, state: State<'_, App>, id: i64) -> CmdResult<Option<String>> {
    let left = state.engine.unsubscribe(id).await?;
    if let Some(address) = left.as_deref().filter(|a| a.starts_with("https://")) {
        open_external(&app, address)?;
    }
    Ok(left)
}

/// Always load pictures from this sender.
#[tauri::command]
pub fn trust_sender(state: State<App>, address: String) -> CmdResult<()> {
    let mut settings = state.engine.settings();
    if !settings.image_senders.contains(&address) {
        settings.image_senders.push(address);
        state.engine.set_settings(&settings)?;
    }
    Ok(())
}

#[tauri::command]
pub fn refresh(state: State<App>) {
    state.engine.refresh();
}

#[tauri::command]
pub async fn contacts(state: State<'_, App>, text: String) -> CmdResult<Vec<(String, String)>> {
    Ok(state.engine.store.contacts(&text)?)
}

#[tauri::command]
pub async fn save_draft(state: State<'_, App>, draft: Draft) -> CmdResult<i64> {
    Ok(state.engine.save_draft(&draft)?)
}

#[tauri::command]
pub async fn drafts(state: State<'_, App>) -> CmdResult<Vec<Draft>> {
    Ok(state.engine.drafts()?)
}

#[tauri::command]
pub async fn delete_draft(state: State<'_, App>, id: i64) -> CmdResult<()> {
    Ok(state.engine.delete_draft(id)?)
}

#[tauri::command]
pub async fn send(state: State<'_, App>, draft: Draft, at: Option<i64>) -> CmdResult<i64> {
    Ok(state.engine.send(&draft, at)?)
}

#[tauri::command]
pub async fn outbox(state: State<'_, App>) -> CmdResult<Vec<Outgoing>> {
    Ok(state.engine.outbox()?)
}

#[tauri::command]
pub async fn unsend(state: State<'_, App>, id: i64) -> CmdResult<Draft> {
    Ok(state.engine.unsend(id)?)
}

#[tauri::command]
pub async fn forwarded(state: State<'_, App>, id: i64) -> CmdResult<Vec<Attach>> {
    Ok(state.engine.forwarded(id).await?)
}

#[tauri::command]
pub async fn rules(state: State<'_, App>) -> CmdResult<Vec<Rule>> {
    Ok(state.engine.store.rules()?)
}

#[tauri::command]
pub async fn save_rule(state: State<'_, App>, rule: Rule) -> CmdResult<i64> {
    Ok(state.engine.store.save_rule(&rule)?)
}

#[tauri::command]
pub async fn delete_rule(state: State<'_, App>, id: i64) -> CmdResult<()> {
    Ok(state.engine.store.delete_rule(id)?)
}

#[tauri::command]
pub async fn preview_rule(state: State<'_, App>, rule: Rule) -> CmdResult<(usize, Vec<Head>)> {
    Ok(state.engine.preview_rule(&rule)?)
}

#[tauri::command]
pub async fn run_rules(state: State<'_, App>, ids: Vec<i64>, account: Option<i64>, dry: bool) -> CmdResult<Ran> {
    let engine = state.engine.clone();
    blocking(move || Ok(engine.run_rules(&ids, account, dry)?)).await
}

/// What the inbox is made of, and rules that would tidy it.
#[tauri::command]
pub async fn analyze(state: State<'_, App>, account: Option<i64>) -> CmdResult<Analysis> {
    let engine = state.engine.clone();
    blocking(move || Ok(engine.analyze(account)?)).await
}

#[tauri::command]
pub async fn report(state: State<'_, App>, account: Option<i64>, days: Option<u32>) -> CmdResult<Vec<Item>> {
    let engine = state.engine.clone();
    blocking(move || Ok(engine.report(account, days)?)).await
}

#[tauri::command]
pub async fn set_importance(state: State<'_, App>, address: String, important: Option<bool>) -> CmdResult<()> {
    Ok(state.engine.set_importance(&address, important)?)
}

#[tauri::command]
pub async fn dismiss_suggestion(state: State<'_, App>, key: String) -> CmdResult<()> {
    Ok(state.engine.store.dismiss_suggestion(&key)?)
}

#[tauri::command]
pub fn settings(state: State<App>) -> Settings {
    state.engine.settings()
}

#[tauri::command]
pub fn set_settings(state: State<App>, settings: Settings) -> CmdResult<()> {
    // The updater's memory of what it has seen is not the window's to change.
    let current = state.engine.settings();
    let settings = Settings { update_seen: current.update_seen, update_checked: current.update_checked, ..settings };
    Ok(state.engine.set_settings(&settings)?)
}

#[tauri::command]
pub fn set_autostart(app: AppHandle, enabled: bool) -> CmdResult<()> {
    shell::set_autostart(&app, enabled).map_err(|e| CmdError::new("failed", format!("Couldn't change start at login: {e}")))
}

#[tauri::command]
pub async fn calendars(state: State<'_, App>) -> CmdResult<Vec<Calendar>> {
    Ok(state.engine.store.calendars()?)
}

#[tauri::command]
pub async fn set_calendar(state: State<'_, App>, id: i64, name: String, color: String, enabled: bool) -> CmdResult<()> {
    Ok(state.engine.store.set_calendar(id, &name, &color, enabled)?)
}

#[tauri::command]
pub async fn remove_calendar(state: State<'_, App>, id: i64) -> CmdResult<()> {
    Ok(state.engine.remove_calendar(id)?)
}

#[tauri::command]
pub async fn sync_calendars(state: State<'_, App>) -> CmdResult<()> {
    state.engine.sync_calendars().await;
    Ok(())
}

#[tauri::command]
pub async fn occurrences(state: State<'_, App>, from: i64, to: i64) -> CmdResult<Vec<Occurrence>> {
    Ok(state.engine.store.occurrences(from, to.min(from.saturating_add(400 * 86_400)))?)
}

#[tauri::command]
pub async fn save_event(state: State<'_, App>, input: calendar::Input) -> CmdResult<()> {
    Ok(state.engine.save_event(input).await?)
}

#[tauri::command]
pub async fn delete_event(state: State<'_, App>, id: i64, original: Option<i64>) -> CmdResult<()> {
    Ok(state.engine.delete_event(id, original).await?)
}

#[tauri::command]
pub async fn respond(state: State<'_, App>, id: i64, status: String, calendar: Option<i64>) -> CmdResult<()> {
    Ok(state.engine.respond(id, &status, calendar).await?)
}

#[tauri::command]
pub async fn add_local_calendar(state: State<'_, App>, name: String) -> CmdResult<()> {
    Ok(state.engine.add_local_calendar(&name)?)
}

#[tauri::command]
pub async fn subscribe_calendar(state: State<'_, App>, url: String, name: String) -> CmdResult<()> {
    Ok(state.engine.subscribe_calendar(url, name).await?)
}

#[tauri::command]
pub async fn add_dav_calendars(state: State<'_, App>, url: String, user: String, password: String) -> CmdResult<usize> {
    Ok(state.engine.add_dav_calendars(url, user, password).await?)
}

#[tauri::command]
pub async fn connect_google_calendar(app: AppHandle, state: State<'_, App>, account: i64) -> CmdResult<usize> {
    Ok(state.engine.connect_google_calendar(account, browser(app.clone())).await?)
}

#[tauri::command]
pub fn open_url(app: AppHandle, url: String) -> CmdResult<()> {
    open_external(&app, &url)
}

/// Makes Simple Mail the program that opens mailto: links.
#[tauri::command]
pub async fn set_default_mail() -> CmdResult<()> {
    blocking(|| {
        if !cfg!(target_os = "linux") {
            return Err(CmdError::invalid("Choose the default mail app in your system's settings"));
        }
        // An AppImage has no desktop entry to point the system at.
        if std::env::var_os("APPIMAGE").is_some() {
            return Err(CmdError::invalid(
                "This needs the deb, rpm, Arch or Flatpak package; an AppImage isn't registered with the system",
            ));
        }
        let desktop = if std::env::var_os("FLATPAK_ID").is_some() { "dev.simplemail.desktop.desktop" } else { "Simple Mail.desktop" };
        let status = std::process::Command::new("xdg-mime").args(["default", desktop, "x-scheme-handler/mailto"]).status()?;
        if status.success() { Ok(()) } else { Err(CmdError::invalid("Choose the default mail app in your system's settings")) }
    })
    .await
}
