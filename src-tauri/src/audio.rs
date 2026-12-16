//! Bluetooth audio: the PC acts as an A2DP sink for the phone, with auto-reconnect.

use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use windows::{
    core::{IInspectable, Ref, HSTRING},
    Devices::Enumeration::DeviceInformation,
    Foundation::TypedEventHandler,
    Media::Audio::{
        AudioPlaybackConnection, AudioPlaybackConnectionOpenResultStatus,
        AudioPlaybackConnectionState,
    },
};

use crate::{
    config,
    state::{err, AppState},
};

/// Seconds to wait between reconnect attempts. The last value repeats forever,
/// so an idle, out-of-range phone costs one cheap attempt every 30 seconds.
const RETRY_DELAYS: [u64; 5] = [2, 4, 8, 15, 30];

#[derive(Serialize)]
pub struct Device {
    id: String,
    name: String,
    connected: bool,
    /// True when the user wants it connected but it is not yet (reconnecting).
    wanted: bool,
}

fn notify(app: &AppHandle) {
    let _ = app.emit("devices-changed", ());
}

/// Paired devices that can stream audio to this PC (blocking WinRT call).
pub fn list_blocking(app: &AppHandle) -> Result<Vec<Device>, String> {
    let selector = AudioPlaybackConnection::GetDeviceSelector().map_err(err)?;
    let found = DeviceInformation::FindAllAsyncAqsFilter(&selector)
        .map_err(err)?
        .get()
        .map_err(err)?;
    let st = app.state::<AppState>();
    let live = st.live.lock().unwrap();
    let wanted = st.wanted.lock().unwrap();
    let mut out = Vec::new();
    for d in found {
        let id = d.Id().map_err(err)?.to_string();
        out.push(Device {
            name: d.Name().map_err(err)?.to_string(),
            connected: live.contains_key(&id),
            wanted: wanted.contains(&id),
            id,
        });
    }
    Ok(out)
}

/// One connection attempt. On success the connection is kept alive in state.
pub fn connect_blocking(app: &AppHandle, id: String) -> Result<(), String> {
    if app.state::<AppState>().live.lock().unwrap().contains_key(&id) {
        return Ok(());
    }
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

    // When the phone disconnects or goes out of range the connection closes on its
    // own: drop it, tell the UI, and reconnect if the user still wants it.
    let handle = app.clone();
    let handler_id = id.clone();
    conn.StateChanged(&TypedEventHandler::new(
        move |sender: Ref<AudioPlaybackConnection>, _: Ref<IInspectable>| {
            if let Some(c) = sender.as_ref() {
                let closed = c.State().unwrap_or(AudioPlaybackConnectionState::Closed)
                    == AudioPlaybackConnectionState::Closed;
                if closed {
                    {
                        let st = handle.state::<AppState>();
                        let mut live = st.live.lock().unwrap();
                        // Only remove if it is still this same connection (not a newer one).
                        if live.get(&handler_id).is_some_and(|stored| stored == c) {
                            live.remove(&handler_id);
                        }
                    }
                    notify(&handle);
                    let still_wanted = handle
                        .state::<AppState>()
                        .wanted
                        .lock()
                        .unwrap()
                        .contains(&handler_id);
                    if still_wanted {
                        start_retry(&handle, handler_id.clone());
                    }
                }
            }
            Ok(())
        },
    ))
    .map_err(err)?;

    app.state::<AppState>().live.lock().unwrap().insert(id, conn);
    Ok(())
}

/// The user pressed Connect: remember the wish, try now, and keep retrying on failure.
pub fn user_connect(app: &AppHandle, id: String) -> Result<(), String> {
    app.state::<AppState>().wanted.lock().unwrap().insert(id.clone());
    config::save_wanted(app);
    match connect_blocking(app, id.clone()) {
        Ok(()) => Ok(()),
        Err(e) => {
            start_retry(app, id);
            Err(format!("{e} Retrying automatically in the background."))
        }
    }
}

/// The user pressed Disconnect or Stop.
pub fn disconnect_blocking(app: &AppHandle, id: &str) {
    // Forget the device first so the Closed event below does not trigger a reconnect.
    let st = app.state::<AppState>();
    st.wanted.lock().unwrap().remove(id);
    config::save_wanted(app);
    // Release the lock before Close(): Close() fires StateChanged, which locks again.
    let conn = st.live.lock().unwrap().remove(id);
    if let Some(conn) = conn {
        let _ = conn.Close();
    }
}

/// Keep trying to (re)connect `id` in the background until it works or the user
/// stops wanting it. One loop per device; sleeping costs no CPU.
pub fn start_retry(app: &AppHandle, id: String) {
    if !app
        .state::<AppState>()
        .retrying
        .lock()
        .unwrap()
        .insert(id.clone())
    {
        return; // a loop is already running for this device
    }
    let app = app.clone();
    std::thread::spawn(move || {
        loop {
            let mut attempt = 0;
            loop {
                let wait = RETRY_DELAYS[attempt.min(RETRY_DELAYS.len() - 1)];
                attempt += 1;
                std::thread::sleep(Duration::from_secs(wait));
                let st = app.state::<AppState>();
                if !st.wanted.lock().unwrap().contains(&id) {
                    break;
                }
                if st.live.lock().unwrap().contains_key(&id) {
                    break;
                }
                if connect_blocking(&app, id.clone()).is_ok() {
                    break;
                }
            }
            let st = app.state::<AppState>();
            st.retrying.lock().unwrap().remove(&id);
            // The new connection may have dropped just before we exited; if so, go again.
            let needs_more = st.wanted.lock().unwrap().contains(&id)
                && !st.live.lock().unwrap().contains_key(&id)
                && st.retrying.lock().unwrap().insert(id.clone());
            if !needs_more {
                break;
            }
        }
        notify(&app);
    });
}

/// At startup: reconnect devices the user wanted connected last time the app ran.
pub fn restore(app: &AppHandle) {
    for id in config::load_wanted(app) {
        app.state::<AppState>().wanted.lock().unwrap().insert(id.clone());
        start_retry(app, id);
    }
}
