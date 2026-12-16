//! Tiny on-disk settings in the app's config folder.

use std::path::PathBuf;

use tauri::{AppHandle, Manager};

use crate::state::AppState;

fn path(app: &AppHandle, name: &str) -> Option<PathBuf> {
    app.path().app_config_dir().ok().map(|d| d.join(name))
}

fn write(app: &AppHandle, name: &str, contents: &str) {
    let Some(p) = path(app, name) else { return };
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(p, contents);
}

fn read(app: &AppHandle, name: &str) -> Option<String> {
    path(app, name).and_then(|p| std::fs::read_to_string(p).ok())
}

// ----- audio devices the user wants kept connected -----

const WANTED_FILE: &str = "auto_devices.json";

pub fn save_wanted(app: &AppHandle) {
    let ids: Vec<String> = app
        .state::<AppState>()
        .wanted
        .lock()
        .unwrap()
        .iter()
        .cloned()
        .collect();
    write(
        app,
        WANTED_FILE,
        &serde_json::to_string(&ids).unwrap_or_default(),
    );
}

pub fn load_wanted(app: &AppHandle) -> Vec<String> {
    read(app, WANTED_FILE)
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

// ----- clipboard sync on/off -----

const CLIP_FILE: &str = "clip_sync";

pub fn save_clip_flag(app: &AppHandle, on: bool) {
    write(app, CLIP_FILE, if on { "1" } else { "0" });
}

pub fn load_clip_flag(app: &AppHandle) -> bool {
    read(app, CLIP_FILE).is_some_and(|s| s.trim() == "1")
}
