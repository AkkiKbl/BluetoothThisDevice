//! Bluetooth audio: the PC acts as an A2DP sink for the phone, with auto-reconnect.

use std::{
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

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
    audio_recovery, config, discovery,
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

const LIST_TIMEOUT: Duration = Duration::from_secs(10);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);

/// Wait for a WinRT async operation, but give up (and cancel it) after `timeout`
/// so a phone that never answers cannot hang the app.
///
/// `status` returns the raw AsyncStatus value: 0 started, 1 completed, 2 cancelled, 3 error.
fn wait_async(
    status: impl Fn() -> windows::core::Result<i32>,
    cancel: impl Fn(),
    timeout: Duration,
    what: &str,
) -> Result<(), String> {
    let deadline = Instant::now() + timeout;
    loop {
        match status().map_err(err)? {
            0 => {
                if Instant::now() >= deadline {
                    cancel();
                    return Err(format!("{what} timed out."));
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            1 => return Ok(()),
            2 => return Err(format!("{what} was cancelled.")),
            _ => return Err(format!("{what} failed.")),
        }
    }
}

fn notify(app: &AppHandle) {
    let _ = app.emit("devices-changed", ());
}

/// Paired devices that can stream audio to this PC (blocking WinRT call).
pub fn list_blocking(app: &AppHandle) -> Result<Vec<Device>, String> {
    // Rebuilds the device watcher if Windows stopped it.
    discovery::ensure(app);
    let selector = AudioPlaybackConnection::GetDeviceSelector().map_err(|e| {
        format!("Bluetooth audio discovery unavailable: {e}. Check Bluetooth settings.")
    })?;
    let search = DeviceInformation::FindAllAsyncAqsFilter(&selector).map_err(err)?;
    wait_async(
        || search.Status().map(|s| s.0),
        || {
            let _ = search.Cancel();
        },
        LIST_TIMEOUT,
        "Listing devices",
    )?;
    let found = search.GetResults().map_err(err)?;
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
    if app
        .state::<AppState>()
        .live
        .lock()
        .unwrap()
        .contains_key(&id)
    {
        return Ok(());
    }
    let conn =
        AudioPlaybackConnection::TryCreateFromId(&HSTRING::from(id.as_str())).map_err(err)?;
    let start = conn.StartAsync().map_err(err)?;
    let started = wait_async(
        || start.Status().map(|s| s.0),
        || {
            let _ = start.Cancel();
        },
        CONNECT_TIMEOUT,
        "Connecting",
    );
    if let Err(e) = started {
        let _ = conn.Close();
        return Err(e);
    }
    let open = conn.OpenAsync().map_err(err)?;
    let opened = wait_async(
        || open.Status().map(|s| s.0),
        || {
            let _ = open.Cancel();
        },
        CONNECT_TIMEOUT,
        "Connecting",
    );
    if let Err(e) = opened {
        let _ = conn.Close();
        return Err(e);
    }
    let result = open.GetResults().map_err(err)?;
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
                    let st = handle.state::<AppState>();
                    let still_wanted = !st.quitting.load(Ordering::Relaxed)
                        && st.wanted.lock().unwrap().contains(&handler_id);
                    if still_wanted {
                        start_retry(&handle, handler_id.clone());
                    }
                }
            }
            Ok(())
        },
    ))
    .map_err(err)?;

    app.state::<AppState>()
        .live
        .lock()
        .unwrap()
        .insert(id, conn);
    Ok(())
}

/// The user pressed Connect: remember the wish, try now, and keep retrying on failure.
pub fn user_connect(app: &AppHandle, id: String) -> Result<(), String> {
    app.state::<AppState>()
        .wanted
        .lock()
        .unwrap()
        .insert(id.clone());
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

/// Close every live connection when the app quits. The saved "keep connected" list is
/// left alone, so the same devices reconnect on the next start.
pub fn close_all(app: &AppHandle) {
    let st = app.state::<AppState>();
    st.quitting.store(true, Ordering::Relaxed);
    // Release the lock before Close(): Close() fires StateChanged, which locks again.
    let conns: Vec<_> = st.live.lock().unwrap().drain().map(|(_, c)| c).collect();
    for conn in conns {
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
                if st.quitting.load(Ordering::Relaxed) || !st.wanted.lock().unwrap().contains(&id) {
                    break;
                }
                if st.live.lock().unwrap().contains_key(&id) {
                    break;
                }
                if connect_blocking(&app, id.clone()).is_ok() {
                    // After an automatic reconnect Windows sometimes leaves the audio
                    // session silent; nudge it once if so (see audio_recovery).
                    let (h, i) = (app.clone(), id.clone());
                    std::thread::spawn(move || audio_recovery::recover_after_reconnect(&h, &i));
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
        app.state::<AppState>()
            .wanted
            .lock()
            .unwrap()
            .insert(id.clone());
        start_retry(app, id);
    }
}
