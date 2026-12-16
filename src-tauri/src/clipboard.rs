//! Two-way clipboard sync over the data link.
//!
//! PC -> phone: an event-driven Windows clipboard listener (no polling) sends new text.
//! Phone -> PC: text arriving on the link is placed on the Windows clipboard.
//! `last_clip` remembers the last synced text so the two sides never echo.

use std::{sync::atomic::Ordering, time::Duration};

use tauri::{AppHandle, Emitter, Manager};

use crate::{config, link, state::AppState, wire::MAX_CLIP_BYTES};

pub fn is_enabled(app: &AppHandle) -> bool {
    app.state::<AppState>().clip_sync.load(Ordering::Relaxed)
}

/// Turn sync on or off. Turning it on also starts the data link it needs.
pub fn set_enabled(app: &AppHandle, enabled: bool) -> Result<(), String> {
    if enabled {
        link::start(app)?;
    }
    app.state::<AppState>()
        .clip_sync
        .store(enabled, Ordering::Relaxed);
    config::save_clip_flag(app, enabled);
    Ok(())
}

/// Start the listener thread and restore the saved on/off setting.
/// The listener always runs (it costs nothing while idle); the flag gates sending.
pub fn init(app: &AppHandle) {
    start_monitor(app.clone());
    if config::load_clip_flag(app) {
        app.state::<AppState>()
            .clip_sync
            .store(true, Ordering::Relaxed);
        let h = app.clone();
        std::thread::spawn(move || {
            let _ = link::start(&h);
        });
    }
}

/// Put text received from the phone on the PC clipboard.
pub fn apply_phone_text(app: &AppHandle, text: &str) {
    if text.is_empty() || text.len() > MAX_CLIP_BYTES {
        return;
    }
    // Record it first so the clipboard monitor does not send it straight back.
    *app.state::<AppState>().last_clip.lock().unwrap() = text.to_string();
    for _ in 0..5 {
        if clipboard_win::set_clipboard_string(text).is_ok() {
            let preview: String = text.chars().take(40).collect();
            let _ = app.emit("clip-received", preview);
            return;
        }
        std::thread::sleep(Duration::from_millis(60));
    }
}

/// Read the clipboard text, retrying briefly because Windows often keeps it
/// locked right after the update event.
fn read_clipboard_text() -> Option<String> {
    for _ in 0..5 {
        if let Ok(t) = clipboard_win::get_clipboard_string() {
            return Some(t);
        }
        std::thread::sleep(Duration::from_millis(60));
    }
    None
}

fn start_monitor(app: AppHandle) {
    std::thread::spawn(move || {
        let Ok(mut monitor) = clipboard_win::Monitor::new() else {
            return;
        };
        // Password managers set this format to ask clipboard tools to ignore an item.
        let exclude =
            clipboard_win::raw::register_format("ExcludeClipboardContentFromMonitorProcessing");
        while matches!(monitor.recv(), Ok(true)) {
            if !is_enabled(&app) {
                continue;
            }
            if let Some(f) = exclude {
                if clipboard_win::raw::is_format_avail(f.get()) {
                    continue;
                }
            }
            let Some(text) = read_clipboard_text() else {
                continue;
            };
            if text.is_empty() || text.len() > MAX_CLIP_BYTES {
                continue;
            }
            // Skip repeats and anything that just came from the phone.
            if *app.state::<AppState>().last_clip.lock().unwrap() == text {
                continue;
            }
            if link::send(&app, &text) {
                let preview: String = text.chars().take(40).collect();
                let _ = app.emit("clip-sent", preview);
                *app.state::<AppState>().last_clip.lock().unwrap() = text;
            }
        }
    });
}
