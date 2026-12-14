//! LinkForge desktop shell.
//!
//! This process is a view only. It reads snapshots from `linkforge-daemon` over
//! a local named pipe (Windows) or Unix socket and forwards commands back.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

mod bridge;
mod daemon;

/// Windows runs the program with this argument at sign-in: no window opens.
const START_DAEMON_ONLY: &str = "--start-daemon";

fn main() {
    daemon::ensure_running();
    if std::env::args().any(|argument| argument == START_DAEMON_ONLY) {
        return;
    }
    let result = tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            bridge::get_snapshot,
            bridge::start_pairing,
            bridge::cancel_pairing,
            bridge::disconnect,
            bridge::dismiss_notification,
            bridge::reply_notification,
            bridge::start_mirror,
            bridge::stop_mirror,
            bridge::request_conversations,
            bridge::open_thread,
            bridge::close_thread,
            bridge::send_sms,
            bridge::fetch_photos,
            bridge::fetch_thumbnail,
            bridge::save_photo,
            bridge::list_files,
            bridge::download_file,
            bridge::rename_file,
            bridge::delete_file,
            bridge::save_file,
            bridge::upload_file,
            bridge::pick_file,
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
        ])
        .run(tauri::generate_context!());
    if let Err(error) = result {
        eprintln!("LinkForge shell failed: {error}");
        std::process::exit(1);
    }
}
