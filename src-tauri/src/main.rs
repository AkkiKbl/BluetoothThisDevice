#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::{collections::HashMap, sync::Mutex};

use serde::Serialize;
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Manager, WindowEvent,
};
use windows::{
    core::HSTRING,
    Devices::Enumeration::DeviceInformation,
    Media::Audio::{AudioPlaybackConnection, AudioPlaybackConnectionOpenResultStatus},
};

/// Live A2DP-sink connections keyed by device id. Closing one disconnects the audio.
#[derive(Default)]
struct Connections(Mutex<HashMap<String, AudioPlaybackConnection>>);

#[derive(Serialize)]
struct Device {
    id: String,
    name: String,
    connected: bool,
}

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

fn list_blocking(app: &AppHandle) -> Result<Vec<Device>, String> {
    let selector = AudioPlaybackConnection::GetDeviceSelector().map_err(err)?;
    let found = DeviceInformation::FindAllAsyncAqsFilter(&selector)
        .map_err(err)?
        .get()
        .map_err(err)?;
    let conns = app.state::<Connections>();
    let map = conns.0.lock().unwrap();
    let mut out = Vec::new();
    for d in found {
        let id = d.Id().map_err(err)?.to_string();
        out.push(Device {
            name: d.Name().map_err(err)?.to_string(),
            connected: map.contains_key(&id),
            id,
        });
    }
    Ok(out)
}

fn connect_blocking(app: &AppHandle, id: String) -> Result<(), String> {
    let conn =
        AudioPlaybackConnection::TryCreateFromId(&HSTRING::from(id.as_str())).map_err(err)?;
    conn.StartAsync().map_err(err)?.get().map_err(err)?;
    let result = conn.OpenAsync().map_err(err)?.get().map_err(err)?;
    let status = result.Status().map_err(err)?;
    if status != AudioPlaybackConnectionOpenResultStatus::Success {
        let _ = conn.Close();
        return Err(format!(
            "Phone refused the connection ({status:?}). Is it paired and in range?"
        ));
    }
    app.state::<Connections>()
        .0
        .lock()
        .unwrap()
        .insert(id, conn);
    Ok(())
}

fn disconnect_blocking(app: &AppHandle, id: &str) {
    if let Some(conn) = app.state::<Connections>().0.lock().unwrap().remove(id) {
        let _ = conn.Close();
    }
}

#[tauri::command]
async fn list_devices(app: AppHandle) -> Result<Vec<Device>, String> {
    tauri::async_runtime::spawn_blocking(move || list_blocking(&app))
        .await
        .map_err(err)?
}

#[tauri::command]
async fn connect_device(app: AppHandle, id: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || connect_blocking(&app, id))
        .await
        .map_err(err)?
}

#[tauri::command]
async fn disconnect_device(app: AppHandle, id: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || disconnect_blocking(&app, &id))
        .await
        .map_err(err)
}

fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .manage(Connections::default())
        .invoke_handler(tauri::generate_handler![
            list_devices,
            connect_device,
            disconnect_device
        ])
        .setup(|app| {
            let open = MenuItem::with_id(app, "open", "Open devices", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&open, &quit])?;

            TrayIconBuilder::new()
                .icon(app.default_window_icon().unwrap().clone())
                .tooltip("Bluetooth This Device")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "open" => show_main(app),
                    "quit" => app.exit(0),
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        show_main(tray.app_handle());
                    }
                })
                .build(app)?;
            Ok(())
        })
        // Closing the window hides it to the tray instead of quitting.
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .run(tauri::generate_context!())
        .expect("error while running app");
}
