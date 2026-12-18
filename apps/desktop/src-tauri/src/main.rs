//! LinkForge desktop shell.
//!
//! This process is a view only. It reads snapshots from `linkforge-daemon` over
//! a local named pipe (Windows) or Unix socket and forwards commands back.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

mod bridge;
mod daemon;
mod tray;
mod update;

use tauri::{Manager, RunEvent, WindowEvent};

/// The computer runs the program with this argument at sign-in: only the icon
/// beside the clock appears.
const IN_BACKGROUND: &str = "--background";

/// Set when the desktop has no place for the icon: closing then ends the program.
struct WithoutIcon;

fn main() {
    daemon::ensure_running();
    let in_background = std::env::args().any(|argument| argument == IN_BACKGROUND);
    let app = tauri::Builder::default()
        // A second start shows the window of the first one.
        .plugin(tauri_plugin_single_instance::init(|app, arguments, _| {
            if !arguments.iter().any(|argument| argument == IN_BACKGROUND) {
                tray::show_main_soon(app);
            }
        }))
        .manage(tray::CardState::default())
        .manage(update::UpdateHandle::new())
        .setup(move |app| {
            let app = app.handle();
            if let Err(error) = tray::create(app) {
                eprintln!("cannot show the icon beside the clock: {error}");
                app.manage(WithoutIcon);
            }
            if !in_background {
                tray::show_main(app);
            }
            let updates = app.state::<update::UpdateHandle>().inner().clone();
            update::start_checker(updates);
            Ok(())
        })
        .on_window_event(|window, event| match event {
            WindowEvent::Focused(false) => tray::card_lost_focus(window),
            WindowEvent::CloseRequested { .. } if window.label() == "main" => {
                tray::explain_once(window.app_handle());
            }
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            bridge::get_snapshot,
            bridge::start_pairing,
            bridge::cancel_pairing,
            bridge::disconnect,
            bridge::dismiss_notification,
            bridge::reply_notification,
            bridge::start_mirror,
            bridge::start_app_window,
            bridge::stop_mirror,
            bridge::request_conversations,
            bridge::open_thread,
            bridge::close_thread,
            bridge::send_sms,
            bridge::fetch_photos,
            bridge::fetch_thumbnail,
            bridge::fetch_photo_full,
            bridge::save_photo,
            bridge::delete_photo,
            bridge::list_files,
            bridge::download_file,
            bridge::rename_file,
            bridge::delete_file,
            bridge::save_file,
            bridge::upload_file,
            bridge::cancel_transfer,
            bridge::retry_transfer,
            bridge::clear_transfers,
            bridge::pick_file,
            bridge::pick_files,
            bridge::pick_folder,
            bridge::show_in_folder,
            bridge::ping,
            bridge::send_new_sms,
            bridge::clear_notifications,
            bridge::mute_app,
            bridge::quick_control,
            bridge::media_control,
            bridge::launch_app,
            bridge::dial,
            bridge::call_action,
            bridge::phone_key,
            bridge::set_clipboard,
            bridge::set_language,
            bridge::forget_phones,
            bridge::list_apps,
            bridge::call_log,
            bridge::search_contacts,
            bridge::wallpapers,
            bridge::close_app_window,
            update::update_status,
            update::check_update,
            update::install_update,
            tray::fit_card,
            tray::close_card,
            tray::open_window,
            tray::quit,
        ])
        .build(tauri::generate_context!());
    let app = match app {
        Ok(app) => app,
        Err(error) => {
            eprintln!("LinkForge shell failed: {error}");
            std::process::exit(1);
        }
    };
    app.run(|app, event| {
        // The last window closed: stay beside the clock. Only "Quit" has a code.
        if let RunEvent::ExitRequested {
            code: None, api, ..
        } = event
        {
            if app.try_state::<WithoutIcon>().is_none() {
                api.prevent_exit();
            }
        }
    });
}
