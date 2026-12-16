//! Device discovery: Windows tells us when a paired phone appears, changes or is removed,
//! so the UI list stays current without pressing refresh.

use tauri::{AppHandle, Emitter, Manager};
use windows::{
    Devices::Enumeration::{DeviceInformation, DeviceWatcher, DeviceWatcherStatus},
    Foundation::TypedEventHandler,
    Media::Audio::AudioPlaybackConnection,
};

use crate::state::{err, AppState};

/// A running device watcher. Dropping it unhooks the handlers and stops the watcher.
pub struct Watcher {
    watcher: DeviceWatcher,
    tokens: Vec<(Event, i64)>,
}

#[derive(Clone, Copy)]
enum Event {
    Added,
    Updated,
    Removed,
    Stopped,
}

impl Drop for Watcher {
    fn drop(&mut self) {
        for (event, token) in &self.tokens {
            let _ = match event {
                Event::Added => self.watcher.RemoveAdded(*token),
                Event::Updated => self.watcher.RemoveUpdated(*token),
                Event::Removed => self.watcher.RemoveRemoved(*token),
                Event::Stopped => self.watcher.RemoveStopped(*token),
            };
        }
        let _ = self.watcher.Stop();
    }
}

/// Healthy states: running, or finishing. Anything else needs a restart.
fn healthy(status: DeviceWatcherStatus) -> bool {
    matches!(
        status,
        DeviceWatcherStatus::Started
            | DeviceWatcherStatus::EnumerationCompleted
            | DeviceWatcherStatus::Stopping
    )
}

/// Start the watcher if it is not running, and replace it if it stopped or failed.
/// Cheap to call often; the watcher is only rebuilt when it is unhealthy.
pub fn ensure(app: &AppHandle) {
    let state = app.state::<AppState>();
    let Ok(mut slot) = state.watcher.lock() else {
        return;
    };
    if slot
        .as_ref()
        .and_then(|w| w.watcher.Status().ok())
        .is_some_and(healthy)
    {
        return;
    }
    drop(slot.take());
    match start(app) {
        Ok(w) => *slot = Some(w),
        Err(e) => eprintln!("Bluetooth discovery watcher unavailable: {e}"),
    }
}

fn start(app: &AppHandle) -> Result<Watcher, String> {
    let selector = AudioPlaybackConnection::GetDeviceSelector().map_err(err)?;
    let watcher = DeviceInformation::CreateWatcherAqsFilter(&selector).map_err(err)?;
    let mut guard = Watcher {
        watcher,
        tokens: Vec::new(),
    };

    // Added/Updated/Removed all mean "the list may have changed".
    let h = app.clone();
    let t = guard
        .watcher
        .Added(&TypedEventHandler::new(move |_, _| {
            let _ = h.emit("devices-changed", ());
            Ok(())
        }))
        .map_err(err)?;
    guard.tokens.push((Event::Added, t));

    let h = app.clone();
    let t = guard
        .watcher
        .Updated(&TypedEventHandler::new(move |_, _| {
            let _ = h.emit("devices-changed", ());
            Ok(())
        }))
        .map_err(err)?;
    guard.tokens.push((Event::Updated, t));

    let h = app.clone();
    let t = guard
        .watcher
        .Removed(&TypedEventHandler::new(move |_, _| {
            let _ = h.emit("devices-changed", ());
            Ok(())
        }))
        .map_err(err)?;
    guard.tokens.push((Event::Removed, t));

    // If Windows stops the watcher, the next list refresh rebuilds it via `ensure`.
    let h = app.clone();
    let t = guard
        .watcher
        .Stopped(&TypedEventHandler::new(move |_, _| {
            let _ = h.emit("devices-changed", ());
            Ok(())
        }))
        .map_err(err)?;
    guard.tokens.push((Event::Stopped, t));

    guard.watcher.Start().map_err(err)?;
    Ok(guard)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_running_or_finishing_watchers_are_healthy() {
        assert!(healthy(DeviceWatcherStatus::Started));
        assert!(healthy(DeviceWatcherStatus::EnumerationCompleted));
        assert!(healthy(DeviceWatcherStatus::Stopping));
        assert!(!healthy(DeviceWatcherStatus::Created));
        assert!(!healthy(DeviceWatcherStatus::Stopped));
        assert!(!healthy(DeviceWatcherStatus::Aborted));
    }
}
