//! Commands the UI calls. Each is a thin wrapper; WinRT work runs off the main thread.

use tauri::AppHandle;

use crate::{
    audio::{self, Device},
    clipboard, link,
    state::err,
};

#[tauri::command]
pub async fn list_devices(app: AppHandle) -> Result<Vec<Device>, String> {
    tauri::async_runtime::spawn_blocking(move || audio::list_blocking(&app))
        .await
        .map_err(err)?
}

#[tauri::command]
pub async fn connect_device(app: AppHandle, id: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || audio::user_connect(&app, id))
        .await
        .map_err(err)?
}

#[tauri::command]
pub async fn disconnect_device(app: AppHandle, id: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || audio::disconnect_blocking(&app, &id))
        .await
        .map_err(err)
}

#[tauri::command]
pub fn link_enabled(app: AppHandle) -> bool {
    link::is_running(&app)
}

#[tauri::command]
pub async fn link_set(app: AppHandle, enabled: bool) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        if enabled {
            link::start(&app)
        } else {
            link::stop(&app);
            Ok(())
        }
    })
    .await
    .map_err(err)?
}

#[tauri::command]
pub fn clip_enabled(app: AppHandle) -> bool {
    clipboard::is_enabled(&app)
}

#[tauri::command]
pub async fn clip_set(app: AppHandle, enabled: bool) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || clipboard::set_enabled(&app, enabled))
        .await
        .map_err(err)?
}
