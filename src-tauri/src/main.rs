#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

use serde::Serialize;
mod audio_recovery;
mod reconnect;
mod startup;
use reconnect::{get_auto_reconnect, set_auto_reconnect, ReconnectState};
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, Manager, RunEvent, WindowEvent,
};
use windows::{
    core::HSTRING,
    Devices::Enumeration::{DeviceInformation, DeviceWatcher, DeviceWatcherStatus},
    Foundation::TypedEventHandler,
    Media::Audio::{
        AudioPlaybackConnection, AudioPlaybackConnectionOpenResultStatus,
        AudioPlaybackConnectionState,
    },
};

#[derive(Default)]
struct Connections(Mutex<HashMap<String, Entry>>, AtomicBool, AtomicBool);

impl Connections {
    fn reserve(&self, id: &str) -> Result<Option<Reservation>, String> {
        let mut map = self.0.lock().map_err(err)?;
        if self.1.load(Ordering::Acquire) {
            return Err("Application is shutting down.".into());
        }
        reserve(&mut map, id)
    }

    // Mark the state before the exit handler yields to the cleanup worker.
    fn begin_shutdown(&self) -> bool {
        let map = self.0.lock().unwrap_or_else(|poison| poison.into_inner());
        let first = !self.1.swap(true, Ordering::AcqRel);
        for entry in map.values() {
            if let Entry::Pending(cancelled) = entry {
                cancelled.store(true, Ordering::Release);
            }
        }
        first
    }

    // Keep reservations until their workers finish native cleanup. No new
    // reservations can be created once shutdown starts.
    fn shutdown(&self) {
        self.begin_shutdown();
        loop {
            let live = {
                let mut map = self.0.lock().unwrap_or_else(|poison| poison.into_inner());
                if map.is_empty() {
                    break;
                }
                let ids: Vec<_> = map
                    .iter()
                    .filter_map(|(id, entry)| matches!(entry, Entry::Live(_)).then_some(id.clone()))
                    .collect();
                ids.into_iter()
                    .filter_map(|id| take_for_close(&mut map, &id).map(|live| (id, live)))
                    .collect::<Vec<_>>()
            };
            if live.is_empty() {
                std::thread::sleep(Duration::from_millis(25));
            }
            for (id, mut connection) in live {
                if let Err(error) = connection.close() {
                    eprintln!("Bluetooth shutdown cleanup: {error}");
                }
                drop(connection);
                self.0
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner())
                    .remove(&id);
            }
        }
        self.2.store(true, Ordering::Release);
    }
}

enum Entry {
    Pending(Arc<AtomicBool>),
    Live(LiveConnection),
    Closing,
}

struct LiveConnection {
    conn: AudioPlaybackConnection,
    token: Option<i64>,
    generation: Arc<AtomicBool>,
    closed: bool,
}

impl LiveConnection {
    fn close(&mut self) -> Result<(), String> {
        self.conn
            .Close()
            .map_err(|e| format!("Could not disconnect Bluetooth audio: {e}"))?;
        self.closed = true;
        Ok(())
    }
}

impl Drop for LiveConnection {
    fn drop(&mut self) {
        if let Some(token) = self.token {
            let _ = self.conn.RemoveStateChanged(token);
        }
        if !self.closed {
            let _ = self.conn.Close();
        }
    }
}

#[derive(Serialize)]
struct Device {
    id: String,
    name: String,
    connected: bool,
    connecting: bool,
}

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

fn opened(entry: &Entry) -> bool {
    matches!(entry, Entry::Live(live) if live.conn.State().ok() == Some(AudioPlaybackConnectionState::Opened))
}

fn list_blocking(app: &AppHandle) -> Result<Vec<Device>, String> {
    ensure_watcher(app);
    let selector = AudioPlaybackConnection::GetDeviceSelector().map_err(|e| {
        format!("Bluetooth audio discovery unavailable: {e}. Check Bluetooth settings.")
    })?;
    let enumeration = DeviceInformation::FindAllAsyncAqsFilter(&selector).map_err(err)?;
    wait_until(
        Instant::now() + Duration::from_secs(10),
        &AtomicBool::new(false),
        || enumeration.Status().map(|s| s.0 == 0).map_err(err),
        || {
            let _ = enumeration.Cancel();
        },
    )
    .map_err(|e| format!("Bluetooth device enumeration failed: {e}"))?;
    let found = enumeration.GetResults().map_err(err)?;
    let conns = app.state::<Connections>();
    let ids: Vec<_> = conns.0.lock().map_err(err)?.keys().cloned().collect();
    for id in ids {
        let _ = cleanup_closed(app, &id, None);
    }
    let map = conns.0.lock().map_err(err)?;
    let mut out = Vec::new();
    for d in found {
        let id = d.Id().map_err(err)?.to_string();
        out.push(Device {
            name: d.Name().map_err(err)?.to_string(),
            connected: map.get(&id).is_some_and(opened),
            connecting: matches!(map.get(&id), Some(Entry::Pending(_))),
            id,
        });
    }
    Ok(out)
}

// A shared deadline covers both native asynchronous operations.
fn wait_until(
    deadline: Instant,
    cancelled: &AtomicBool,
    mut pending: impl FnMut() -> Result<bool, String>,
    cancel: impl FnOnce(),
) -> Result<(), String> {
    loop {
        if cancelled.load(Ordering::Acquire) {
            cancel();
            return Err("Connection cancelled.".into());
        }
        if !pending()? {
            return Ok(());
        }
        if Instant::now() >= deadline {
            cancel();
            return Err("Bluetooth connection timed out. Check that the phone is in range.".into());
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

type Reservation = (Arc<AtomicBool>, Option<Entry>);

fn reserve(map: &mut HashMap<String, Entry>, id: &str) -> Result<Option<Reservation>, String> {
    match map.get(id) {
        Some(Entry::Pending(_) | Entry::Closing) => {
            return Err("A connection operation is already in progress.".into())
        }
        Some(entry) if opened(entry) => return Ok(None),
        _ => {}
    }
    let cancelled = Arc::new(AtomicBool::new(false));
    let previous = map.insert(id.to_owned(), Entry::Pending(cancelled.clone()));
    Ok(Some((cancelled, previous)))
}

fn connect_blocking(app: &AppHandle, id: String) -> Result<(), String> {
    let conns = app.state::<Connections>();
    let reconnect = app.state::<ReconnectState>();
    let result = match reconnect.manual_reserve(&conns, &id)? {
        Some(reservation) => connect_reserved(app, id.clone(), reservation),
        None => Ok(()),
    };
    if result.is_ok() {
        reconnect.remember_success(&conns, &id);
    }
    result
}

fn connect_reserved(app: &AppHandle, id: String, reservation: Reservation) -> Result<(), String> {
    let conns = app.state::<Connections>();
    let (cancelled, previous) = reservation;
    if let Some(Entry::Live(mut previous)) = previous {
        if let Err(error) = previous.close() {
            if previous.conn.State().ok() != Some(AudioPlaybackConnectionState::Closed) {
                conns
                    .0
                    .lock()
                    .map_err(err)?
                    .insert(id, Entry::Live(previous));
                return Err(error);
            }
        }
    }
    let result = (|| {
        if cancelled.load(Ordering::Acquire) {
            return Err("Connection cancelled.".into());
        }
        let conn =
            AudioPlaybackConnection::TryCreateFromId(&HSTRING::from(id.as_str())).map_err(err)?;
        let mut live = LiveConnection {
            conn,
            token: None,
            generation: cancelled.clone(),
            closed: false,
        };
        let event_app = app.clone();
        let event_id = id.clone();
        let generation = cancelled.clone();
        live.token = Some(
            live.conn
                .StateChanged(&TypedEventHandler::new(move |_, _| {
                    let app = event_app.clone();
                    let id = event_id.clone();
                    let generation = generation.clone();
                    tauri::async_runtime::spawn_blocking(move || {
                        let _ = cleanup_closed(&app, &id, Some(&generation));
                        let _ = app.emit("connection-changed", ());
                    });
                    Ok(())
                }))
                .map_err(err)?,
        );
        let deadline = Instant::now() + Duration::from_secs(20);
        let start = live.conn.StartAsync().map_err(err)?;
        wait_until(
            deadline,
            &cancelled,
            || start.Status().map(|s| s.0 == 0).map_err(err),
            || {
                let _ = start.Cancel();
            },
        )?;
        start.GetResults().map_err(err)?;
        if cancelled.load(Ordering::Acquire) {
            return Err("Connection cancelled.".into());
        }
        let open = live.conn.OpenAsync().map_err(err)?;
        wait_until(
            deadline,
            &cancelled,
            || open.Status().map(|s| s.0 == 0).map_err(err),
            || {
                let _ = open.Cancel();
            },
        )?;
        let status = open.GetResults().map_err(err)?.Status().map_err(err)?;
        if status != AudioPlaybackConnectionOpenResultStatus::Success {
            return Err(format!(
                "Bluetooth connection failed ({status:?}). Check pairing and media audio."
            ));
        }
        if live.conn.State().map_err(err)? != AudioPlaybackConnectionState::Opened {
            return Err("Bluetooth connection closed before it was established.".into());
        }
        Ok(live)
    })();
    let mut map = conns.0.lock().map_err(err)?;
    let result = if cancelled.load(Ordering::Acquire) {
        drop(map);
        drop(result);
        conns.0.lock().map_err(err)?.remove(&id);
        Err("Connection cancelled.".into())
    } else {
        match result {
            Ok(live) => {
                map.insert(id.clone(), Entry::Live(live));
                drop(map);
                let _ = cleanup_closed(app, &id, Some(&cancelled));
                Ok(())
            }
            Err(error) => {
                map.remove(&id);
                Err(error)
            }
        }
    };
    let _ = app.emit("connection-changed", ());
    result
}

// Retain an exclusive closing reservation until native cleanup finishes.
fn take_for_close(map: &mut HashMap<String, Entry>, id: &str) -> Option<LiveConnection> {
    if !matches!(map.get(id), Some(Entry::Live(_))) {
        return None;
    }
    match map.insert(id.to_owned(), Entry::Closing) {
        Some(Entry::Live(live)) => Some(live),
        _ => unreachable!("live entry checked under lock"),
    }
}

fn finish_close(
    conns: &Connections,
    id: &str,
    mut live: LiveConnection,
    stale: bool,
) -> Result<(), String> {
    let result = live.close();
    if result.is_err() && !stale {
        conns
            .0
            .lock()
            .map_err(err)?
            .insert(id.to_owned(), Entry::Live(live));
    } else {
        drop(live);
        conns.0.lock().map_err(err)?.remove(id);
    }
    result
}

fn cleanup_closed(
    app: &AppHandle,
    id: &str,
    generation: Option<&Arc<AtomicBool>>,
) -> Result<(), String> {
    let conns = app.state::<Connections>();
    let live = {
        let mut map = conns.0.lock().map_err(err)?;
        match map.get(id) {
            Some(Entry::Live(live))
                if generation.is_none_or(|g| Arc::ptr_eq(g, &live.generation))
                    && live.conn.State().ok() == Some(AudioPlaybackConnectionState::Closed) => {}
            _ => return Ok(()),
        }
        take_for_close(&mut map, id)
    };
    if let Some(live) = live {
        finish_close(&conns, id, live, true)?;
    }
    Ok(())
}

fn disconnect_blocking(app: &AppHandle, id: &str) -> Result<(), String> {
    let conns = app.state::<Connections>();
    let live = app
        .state::<ReconnectState>()
        .manual_disconnect(id, &conns)?;
    let result = match live {
        Some(live) => finish_close(&conns, id, live, false),
        None => Ok(()),
    };
    let _ = app.emit("connection-changed", ());
    result
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn watcher_recovery_distinguishes_active_and_failed_states() {
        assert!(watcher_healthy(DeviceWatcherStatus::Started));
        assert!(watcher_healthy(DeviceWatcherStatus::EnumerationCompleted));
        assert!(watcher_healthy(DeviceWatcherStatus::Stopping));
        assert!(!watcher_healthy(DeviceWatcherStatus::Created));
        assert!(!watcher_healthy(DeviceWatcherStatus::Stopped));
        assert!(!watcher_healthy(DeviceWatcherStatus::Aborted));
    }

    #[test]
    fn closing_reservation_blocks_connect_and_cannot_be_taken_twice() {
        let mut map = HashMap::new();
        map.insert("phone".into(), Entry::Closing);
        assert!(reserve(&mut map, "phone").is_err());
        assert!(take_for_close(&mut map, "phone").is_none());
        assert!(matches!(map.get("phone"), Some(Entry::Closing)));
        map.remove("phone");
        assert!(reserve(&mut map, "phone").unwrap().is_some());
    }

    #[test]
    fn shutdown_cancels_all_pending_operations_and_blocks_new_ones() {
        let conns = Arc::new(Connections::default());
        let (first, _) = conns.reserve("first").unwrap().unwrap();
        let (second, _) = conns.reserve("second").unwrap().unwrap();
        assert!(conns.begin_shutdown());
        assert!(first.load(Ordering::Acquire));
        assert!(second.load(Ordering::Acquire));
        assert!(conns.reserve("third").is_err());
        let worker = conns.clone();
        let cleanup = std::thread::spawn(move || worker.shutdown());
        // Simulate asynchronous native cleanup finishing after exit was requested.
        std::thread::sleep(Duration::from_millis(50));
        assert!(!conns.2.load(Ordering::Acquire));
        conns.0.lock().unwrap().remove("first");
        conns.0.lock().unwrap().remove("second");
        cleanup.join().unwrap();
        assert!(conns.2.load(Ordering::Acquire));
        assert!(conns.0.lock().unwrap().is_empty());
    }

    #[test]
    fn shutdown_is_idempotent() {
        let conns = Connections::default();
        conns.shutdown();
        conns.shutdown();
        assert!(conns.reserve("phone").is_err());
    }

    #[test]
    fn duplicate_reservation_is_rejected() {
        let mut map = HashMap::new();
        assert!(reserve(&mut map, "phone").unwrap().is_some());
        assert!(reserve(&mut map, "phone").is_err());
        assert!(reserve(&mut map, "other").unwrap().is_some());
    }

    #[test]
    fn timeout_cancels_native_operation() {
        let called = AtomicBool::new(false);
        assert!(wait_until(
            Instant::now(),
            &AtomicBool::new(false),
            || Ok(true),
            || called.store(true, Ordering::Release)
        )
        .is_err());
        assert!(called.load(Ordering::Acquire));
    }

    #[test]
    fn cancellation_cancels_native_operation() {
        let called = AtomicBool::new(false);
        assert!(wait_until(
            Instant::now() + Duration::from_secs(1),
            &AtomicBool::new(true),
            || Ok(true),
            || called.store(true, Ordering::Release)
        )
        .is_err());
        assert!(called.load(Ordering::Acquire));
    }

    #[test]
    fn completed_operation_is_not_cancelled() {
        assert!(wait_until(
            Instant::now(),
            &AtomicBool::new(false),
            || Ok(false),
            || panic!("completed operation cancelled")
        )
        .is_ok());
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
        .map_err(err)?
}

#[derive(Default)]
struct DiscoveryState(Mutex<Option<DiscoveryWatcher>>, Mutex<Option<Instant>>);

fn watcher_healthy(status: DeviceWatcherStatus) -> bool {
    matches!(
        status,
        DeviceWatcherStatus::Started
            | DeviceWatcherStatus::EnumerationCompleted
            | DeviceWatcherStatus::Stopping
    )
}

fn ensure_watcher(app: &AppHandle) {
    let state = app.state::<DiscoveryState>();
    let Ok(mut watcher) = state.0.lock() else {
        return;
    };
    if app.state::<Connections>().1.load(Ordering::Acquire) {
        return;
    }
    if watcher
        .as_ref()
        .and_then(|w| w.watcher.Status().ok())
        .is_some_and(watcher_healthy)
    {
        return;
    }
    let Ok(mut last_attempt) = state.1.lock() else {
        return;
    };
    if last_attempt.is_some_and(|last| last.elapsed() < Duration::from_secs(5)) {
        return;
    }
    *last_attempt = Some(Instant::now());
    drop(watcher.take());
    match watch_devices(app) {
        Ok(new_watcher) => *watcher = Some(new_watcher),
        Err(error) => eprintln!("Bluetooth discovery watcher unavailable: {error}"),
    }
}

struct DiscoveryWatcher {
    watcher: DeviceWatcher,
    added: Option<i64>,
    updated: Option<i64>,
    removed: Option<i64>,
    stopped: Option<i64>,
}

impl Drop for DiscoveryWatcher {
    fn drop(&mut self) {
        if let Some(t) = self.added {
            let _ = self.watcher.RemoveAdded(t);
        }
        if let Some(t) = self.updated {
            let _ = self.watcher.RemoveUpdated(t);
        }
        if let Some(t) = self.removed {
            let _ = self.watcher.RemoveRemoved(t);
        }
        if let Some(t) = self.stopped {
            let _ = self.watcher.RemoveStopped(t);
        }
        let _ = self.watcher.Stop();
    }
}

fn watch_devices(app: &AppHandle) -> Result<DiscoveryWatcher, String> {
    let selector = AudioPlaybackConnection::GetDeviceSelector().map_err(|e| {
        format!("Bluetooth audio discovery unavailable: {e}. Check Bluetooth settings.")
    })?;
    let watcher = DeviceInformation::CreateWatcherAqsFilter(&selector).map_err(err)?;
    let mut guard = DiscoveryWatcher {
        watcher,
        added: None,
        updated: None,
        removed: None,
        stopped: None,
    };
    let handle = app.clone();
    guard.added = Some(
        guard
            .watcher
            .Added(&TypedEventHandler::new(move |_, _| {
                let _ = handle.emit("devices-changed", ());
                Ok(())
            }))
            .map_err(err)?,
    );
    let handle = app.clone();
    guard.updated = Some(
        guard
            .watcher
            .Updated(&TypedEventHandler::new(move |_, _| {
                let _ = handle.emit("devices-changed", ());
                Ok(())
            }))
            .map_err(err)?,
    );
    let handle = app.clone();
    guard.removed = Some(
        guard
            .watcher
            .Removed(&TypedEventHandler::new(move |_, _| {
                let _ = handle.emit("devices-changed", ());
                Ok(())
            }))
            .map_err(err)?,
    );
    let handle = app.clone();
    guard.stopped = Some(
        guard
            .watcher
            .Stopped(&TypedEventHandler::new(move |_, _| {
                let _ = handle.emit("devices-changed", ());
                Ok(())
            }))
            .map_err(err)?,
    );
    guard.watcher.Start().map_err(err)?;
    Ok(guard)
}
fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
        let _ = app.emit("devices-changed", ());
    }
}

// The UI can request a bounded height for its settings disclosure, but
// cannot change the window's width or request arbitrary window operations.
#[tauri::command]
fn resize_for_settings(window: tauri::WebviewWindow, height: u32) -> Result<u32, String> {
    let scale = window.scale_factor().map_err(err)?;
    let inner = window.inner_size().map_err(err)?;
    if window.is_maximized().map_err(err)? || window.is_fullscreen().map_err(err)? {
        return Ok((f64::from(inner.height) / scale).round() as u32);
    }
    let outer = window.outer_size().map_err(err)?;
    let mut maximum = (700.0 * scale).round() as u32;
    if let Some(monitor) = window.current_monitor().map_err(err)? {
        let decoration = outer.height.saturating_sub(inner.height);
        maximum = maximum.min(monitor.work_area().size.height.saturating_sub(decoration));
    }
    let minimum = (300.0 * scale).round() as u32;
    let target = ((f64::from(height.clamp(300, 700)) * scale).ceil() as u32)
        .min(maximum)
        .max(minimum);
    if target != inner.height {
        window
            .set_size(tauri::PhysicalSize::new(inner.width, target))
            .map_err(err)?;
    }
    Ok((f64::from(target) / scale).round() as u32)
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            show_main(app)
        }))
        .manage(Connections::default())
        .manage(DiscoveryState::default())
        .invoke_handler(tauri::generate_handler![
            list_devices,
            connect_device,
            disconnect_device,
            get_auto_reconnect,
            set_auto_reconnect,
            startup::get_startup,
            startup::set_startup,
            resize_for_settings
        ])
        .setup(|app| {
            if let Err(error) = startup::repair_on_launch() {
                eprintln!("Could not repair startup registration: {error}");
            }
            let path = app.path().app_config_dir()?.join("reconnect.json");
            app.manage(ReconnectState::new(path));
            ensure_watcher(app.handle());
            let open = MenuItem::with_id(app, "open", "Open devices", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&open, &quit])?;

            TrayIconBuilder::new()
                .icon(
                    app.default_window_icon()
                        .ok_or("Application icon missing")?
                        .clone(),
                )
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
            app.state::<ReconnectState>().start(app.handle().clone())?;
            Ok(())
        })
        // Closing the window hides it to the tray instead of quitting.
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .build(tauri::generate_context!())
        .expect("error while initializing app")
        .run(|app, event| {
            if let RunEvent::ExitRequested { api, .. } = event {
                let conns = app.state::<Connections>();
                if !conns.2.load(Ordering::Acquire) {
                    api.prevent_exit();
                    if conns.begin_shutdown() {
                        let app = app.clone();
                        tauri::async_runtime::spawn_blocking(move || {
                            let watcher = app
                                .state::<DiscoveryState>()
                                .0
                                .lock()
                                .unwrap_or_else(|poison| poison.into_inner())
                                .take();
                            drop(watcher);
                            app.state::<ReconnectState>().join();
                            app.state::<Connections>().shutdown();
                            app.exit(0);
                        });
                    }
                }
            }
        });
}
