#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod shell;

use tauri::{Manager, RunEvent, WindowEvent};
use tauri_plugin_autostart::MacosLauncher;

fn fatal(what: &str, e: impl std::fmt::Display) -> ! {
    eprintln!("simple-mail: {what}: {e}");
    std::process::exit(1)
}

fn main() {
    // Opening a second copy shows the first; a mailto: link given to it is passed on.
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, args, _| {
            shell::show(app);
            if let Some(link) = shell::mailto(&args) {
                shell::compose(app, link);
            }
        }))
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_autostart::init(MacosLauncher::LaunchAgent, Some(vec!["--background"])))
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .register_asynchronous_uri_scheme_protocol("sm", |_, request, responder| {
            // Downloads a picture: never on the interface thread.
            std::thread::spawn(move || responder.respond(shell::picture(&request)));
        })
        .setup(|app| {
            shell::setup(app.handle())?;
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event
                && window.state::<commands::App>().engine.settings().background
            {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::startup,
            commands::quit,
            commands::accounts,
            commands::discover,
            commands::add_account,
            commands::add_oauth_account,
            commands::update_account,
            commands::remove_account,
            commands::create_folder,
            commands::rename_folder,
            commands::delete_folder,
            commands::tags,
            commands::create_tag,
            commands::set_tag_color,
            commands::rename_tag,
            commands::delete_tag,
            commands::folders,
            commands::list,
            commands::thread,
            commands::message,
            commands::save_attachment,
            commands::act,
            commands::undo,
            commands::opened,
            commands::unsubscribe,
            commands::trust_sender,
            commands::refresh,
            commands::contacts,
            commands::save_draft,
            commands::drafts,
            commands::delete_draft,
            commands::send,
            commands::outbox,
            commands::unsend,
            commands::forwarded,
            commands::rules,
            commands::save_rule,
            commands::delete_rule,
            commands::preview_rule,
            commands::run_rules,
            commands::analyze,
            commands::report,
            commands::set_importance,
            commands::dismiss_suggestion,
            commands::settings,
            commands::set_settings,
            commands::set_autostart,
            commands::calendars,
            commands::set_calendar,
            commands::remove_calendar,
            commands::sync_calendars,
            commands::occurrences,
            commands::save_event,
            commands::delete_event,
            commands::respond,
            commands::add_local_calendar,
            commands::subscribe_calendar,
            commands::add_dav_calendars,
            commands::connect_google_calendar,
            commands::open_url,
            commands::set_default_mail,
            commands::update::update_check,
            commands::update::update_apply,
        ])
        .build(tauri::generate_context!())
        .unwrap_or_else(|e| fatal("cannot start the user interface", e));

    app.run(|_, event| {
        // With the window hidden or gone the app keeps running until Quit.
        if let RunEvent::ExitRequested { code: None, api, .. } = event {
            api.prevent_exit();
        }
    });
}
