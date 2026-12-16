// Always build as a GUI app (also in debug) so Windows never opens a console window.
#![windows_subsystem = "windows"]

mod audio;
mod audio_recovery;
mod clipboard;
mod commands;
mod config;
mod discovery;
mod link;
mod state;
mod tray;
mod wire;

use state::AppState;

/// Argument Windows passes when launching us at login (see the autostart plugin).
const AUTOSTART_FLAG: &str = "--autostart";

fn main() {
    tauri::Builder::default()
        // Must be registered first. A second launch just brings the running app forward.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            tray::show_main(app);
        }))
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec![AUTOSTART_FLAG]),
        ))
        .manage(AppState::default())
        .invoke_handler(tauri::generate_handler![
            commands::list_devices,
            commands::connect_device,
            commands::disconnect_device,
            commands::link_enabled,
            commands::link_set,
            commands::clip_enabled,
            commands::clip_set,
        ])
        .setup(|app| {
            tray::build(app)?;

            // Opened by the user: show the UI. Started by Windows at login: stay in the tray.
            if !std::env::args().any(|a| a == AUTOSTART_FLAG) {
                tray::show_main(app.handle());
            }

            discovery::ensure(app.handle());
            clipboard::init(app.handle());
            audio::restore(app.handle());
            Ok(())
        })
        .on_window_event(tray::on_window_event)
        .run(tauri::generate_context!())
        .expect("error while running app");
}
