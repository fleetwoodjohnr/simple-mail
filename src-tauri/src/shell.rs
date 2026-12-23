//! The desktop around the window: starting up, tray, notifications, start at login, and the
//! protocol remote pictures come through.

use tauri::http::{Request, Response};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_notification::NotificationExt;

use simple_mail_core::engine::{Engine, Event};
use simple_mail_core::net;
use simple_mail_core::secrets::Secrets;

use crate::commands::App;

/// The first `mailto:` argument.
pub fn mailto(args: &[String]) -> Option<String> {
    args.iter().skip(1).find(|a| a.len() > 7 && a[..7].eq_ignore_ascii_case("mailto:")).cloned()
}

pub fn show(app: &AppHandle) {
    let window = match app.get_webview_window("main") {
        Some(w) => w,
        None => match WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
            .title("Simple Mail")
            .inner_size(1280.0, 820.0)
            .min_inner_size(720.0, 480.0)
            .decorations(false)
            // Files dropped onto the composer arrive in the page, not as paths.
            .disable_drag_drop_handler()
            .build()
        {
            Ok(w) => w,
            Err(e) => return eprintln!("simple-mail: cannot open the window: {e}"),
        },
    };
    let _ = window.show();
    let _ = window.unminimize();
    let _ = window.set_focus();
}

pub fn compose(app: &AppHandle, link: String) {
    // A window still loading reads it at startup instead.
    *app.state::<App>().pending.lock().unwrap_or_else(|e| e.into_inner()) = Some(link.clone());
    let _ = app.emit("compose", link);
}

/// Autostart for a copy installed with Flatpak, which the plugin can't reach from the sandbox.
fn flatpak_autostart(enabled: bool) -> std::io::Result<()> {
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from).ok_or_else(|| std::io::Error::other("no home"))?;
    let file = home.join(".config/autostart/dev.simplemail.desktop.desktop");
    if !enabled {
        return match std::fs::remove_file(file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    std::fs::create_dir_all(file.parent().unwrap_or(&home))?;
    std::fs::write(
        file,
        "[Desktop Entry]\nType=Application\nName=Simple Mail\nExec=flatpak run dev.simplemail.desktop --background\nIcon=dev.simplemail.desktop\nTerminal=false\n",
    )
}

pub fn set_autostart(app: &AppHandle, enabled: bool) -> Result<(), String> {
    if std::env::var_os("FLATPAK_ID").is_some() {
        return flatpak_autostart(enabled).map_err(|e| e.to_string());
    }
    let launcher = app.autolaunch();
    if enabled { launcher.enable() } else { launcher.disable() }.map_err(|e| e.to_string())
}

pub fn autostart_enabled(app: &AppHandle) -> bool {
    if std::env::var_os("FLATPAK_ID").is_some() {
        return std::env::var_os("HOME")
            .is_some_and(|h| std::path::Path::new(&h).join(".config/autostart/dev.simplemail.desktop.desktop").exists());
    }
    app.autolaunch().is_enabled().unwrap_or(false)
}

fn on_event(app: &AppHandle, event: Event) {
    let notify = |title: &str, body: &str| {
        let _ = app.notification().builder().title(title).body(body).show();
    };
    match &event {
        Event::NewMail { from, subject, .. } => notify(from, subject),
        Event::Reminder { title, body } => notify(title, body),
        _ => {}
    }
    let _ = app.emit("engine", event);
}

pub fn setup(app: &AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    let data = app.path().data_dir()?.join("simple-mail");
    let secrets = Secrets::open(data.join("secrets.json"), data.join("mail.db").exists());
    let handle = app.clone();
    // The engine starts its tasks on the app's async runtime.
    let engine = tauri::async_runtime::block_on(async move {
        let engine = Engine::open(&data, secrets, move |event| on_event(&handle, event))?;
        engine.start()?;
        Ok::<_, simple_mail_core::Error>(engine)
    })
    .unwrap_or_else(|e| {
        // Started at login there is no window and no terminal to say why.
        let _ = app.notification().builder().title("Simple Mail could not start").body(e.to_string()).show();
        crate::fatal("cannot open your mail", e)
    });

    // On the very first start, start at login from now on; after that it is the person's choice.
    if !cfg!(debug_assertions) && engine.store.setting("autostart")?.is_none() && set_autostart(app, true).is_ok() {
        engine.store.set_setting("autostart", "set")?;
    }
    let args: Vec<String> = std::env::args().collect();
    app.manage(App { engine, pending: std::sync::Mutex::new(mailto(&args)), updates: Default::default() });

    let item = |id, text| MenuItem::with_id(app, id, text, true, None::<&str>);
    let menu = Menu::with_items(
        app,
        &[&item("open", "Open Simple Mail")?, &item("compose", "New message")?, &item("check", "Check for mail")?, &item("quit", "Quit")?],
    )?;
    let mut tray =
        TrayIconBuilder::with_id("tray").tooltip("Simple Mail").menu(&menu).on_menu_event(|app, event| match event.id().as_ref() {
            "open" => show(app),
            "compose" => {
                show(app);
                compose(app, "mailto:".into());
            }
            "check" => app.state::<App>().engine.refresh(),
            "quit" => app.exit(0),
            _ => {}
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    // A desktop with no tray still works: opening the app again shows the window. The tray
    // library panics when it is not installed, so that is caught too.
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| tray.build(app).map(drop))) {
        Ok(Ok(())) => {}
        Ok(Err(e)) => eprintln!("simple-mail: no tray icon: {e}"),
        Err(_) => eprintln!("simple-mail: no tray icon: the tray library is not installed"),
    }
    if !args.iter().any(|a| a == "--background") {
        show(app);
    }
    Ok(())
}

/// `sm://localhost/img?u=<address>`: a remote picture, fetched without cookies or referrer, from
/// the public internet only.
pub fn picture(request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
    let refused = || Response::builder().status(404).body(Vec::new()).unwrap_or_default();
    let address = request.uri().query().and_then(|q| q.strip_prefix("u=")).map(percent_decode);
    let Some(address) = address else { return refused() };
    match net::fetch_public(&address, None, 10 << 20) {
        Ok((kind, bytes)) if kind.starts_with("image/") && !kind.starts_with("image/svg") => {
            Response::builder().header("Content-Type", kind).header("X-Content-Type-Options", "nosniff").body(bytes).unwrap_or_default()
        }
        _ => refused(),
    }
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        match (bytes[i], bytes.get(i + 1).copied().and_then(hex), bytes.get(i + 2).copied().and_then(hex)) {
            (b'%', Some(a), Some(b)) => {
                out.push((a * 16 + b) as u8);
                i += 3;
            }
            (c, ..) => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_and_addresses() {
        let args: Vec<String> = ["simple-mail", "--background", "MAILTO:a@b.c"].iter().map(|s| s.to_string()).collect();
        assert_eq!(mailto(&args).as_deref(), Some("MAILTO:a@b.c"));
        assert_eq!(percent_decode("https%3A%2F%2Fx%2Fa%20b%"), "https://x/a b%");
    }
}
