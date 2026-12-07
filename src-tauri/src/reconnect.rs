use super::*;
use serde::Deserialize;
use std::{
    fs,
    path::{Path, PathBuf},
    thread::JoinHandle,
};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default)]
struct Preferences {
    enabled: bool,
    last_device: Option<String>,
    suspended: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            enabled: true,
            last_device: None,
            suspended: false,
        }
    }
}

impl Preferences {
    fn target(&self) -> Option<&str> {
        if self.enabled && !self.suspended {
            self.last_device.as_deref()
        } else {
            None
        }
    }

    fn connected(&mut self, id: &str) {
        self.last_device = Some(id.to_owned());
        self.suspended = false;
    }

    fn disconnected(&mut self, id: &str) {
        if self.last_device.as_deref() == Some(id) {
            self.suspended = true;
        }
    }
}

fn load(path: &Path) -> Preferences {
    match fs::read(path) {
        Ok(bytes) => match serde_json::from_slice(&bytes) {
            Ok(prefs) => prefs,
            Err(error) => {
                eprintln!("Invalid reconnect preferences: {error}");
                Preferences::default()
            }
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Preferences::default(),
        Err(error) => {
            eprintln!("Could not read reconnect preferences: {error}");
            Preferences::default()
        }
    }
}

fn save(path: &Path, prefs: &Preferences) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(err)?;
    }
    let tmp = path.with_extension("tmp");
    let bytes = serde_json::to_vec(prefs).map_err(err)?;
    fs::write(&tmp, bytes).map_err(err)?;
    fs::rename(&tmp, path).map_err(err)
}

struct Policy {
    prefs: Preferences,
    path: PathBuf,
    active: Option<(String, Arc<AtomicBool>)>,
}

impl Policy {
    fn cancel_active(&self) {
        if let Some((_, token)) = &self.active {
            token.store(true, Ordering::Release);
        }
    }

    fn persist(&self) {
        if let Err(error) = save(&self.path, &self.prefs) {
            eprintln!("Could not save reconnect preferences: {error}");
        }
    }
}

pub(super) struct ReconnectState {
    policy: Mutex<Policy>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl ReconnectState {
    pub(super) fn new(path: PathBuf) -> Self {
        Self {
            policy: Mutex::new(Policy {
                prefs: load(&path),
                path,
                active: None,
            }),
            worker: Mutex::new(None),
        }
    }

    // Lock order is always policy -> connection map. Automatic reservations
    // cannot slip between a manual disconnect/disable and its cancellation.
    pub(super) fn manual_reserve(
        &self,
        conns: &Connections,
        id: &str,
    ) -> Result<Option<Reservation>, String> {
        let policy = self.policy.lock().map_err(err)?;
        if policy
            .active
            .as_ref()
            .is_some_and(|(target, _)| target != id)
        {
            policy.cancel_active();
        }
        conns.reserve(id)
    }

    pub(super) fn remember_success(&self, conns: &Connections, id: &str) {
        let Ok(mut policy) = self.policy.lock() else {
            return;
        };
        let Ok(map) = conns.0.lock() else {
            return;
        };
        if conns.1.load(Ordering::Acquire) || !map.get(id).is_some_and(opened) {
            return;
        }
        let old = policy.prefs.clone();
        policy.prefs.connected(id);
        drop(map);
        if old != policy.prefs {
            policy.persist();
        }
    }

    pub(super) fn manual_disconnect(
        &self,
        id: &str,
        conns: &Connections,
    ) -> Result<Option<LiveConnection>, String> {
        let mut policy = self.policy.lock().map_err(err)?;
        let mut map = conns.0.lock().map_err(err)?;
        let old = policy.prefs.clone();
        policy.prefs.disconnected(id);
        if policy
            .active
            .as_ref()
            .is_some_and(|(target, _)| target == id)
        {
            policy.cancel_active();
        }
        let result = match map.get(id) {
            Some(Entry::Pending(token)) => {
                token.store(true, Ordering::Release);
                Ok(None)
            }
            Some(Entry::Closing) => Err("Disconnection is already in progress.".into()),
            _ => Ok(take_for_close(&mut map, id)),
        };
        drop(map);
        if old != policy.prefs {
            policy.persist();
        }
        result
    }

    pub(super) fn enabled(&self) -> Result<bool, String> {
        Ok(self.policy.lock().map_err(err)?.prefs.enabled)
    }

    pub(super) fn set_enabled(&self, enabled: bool) -> Result<(), String> {
        let mut policy = self.policy.lock().map_err(err)?;
        let mut next = policy.prefs.clone();
        next.enabled = enabled;
        save(&policy.path, &next)?;
        policy.prefs = next;
        if !enabled {
            policy.cancel_active();
        }
        Ok(())
    }

    pub(super) fn start(&self, app: AppHandle) -> Result<(), String> {
        let mut worker = self.worker.lock().map_err(err)?;
        *worker = Some(
            std::thread::Builder::new()
                .name("bluetooth-reconnect".into())
                .spawn(move || run(app))
                .map_err(err)?,
        );
        Ok(())
    }

    pub(super) fn join(&self) {
        if let Some(worker) = self.worker.lock().unwrap_or_else(|p| p.into_inner()).take() {
            worker.thread().unpark();
            let _ = worker.join();
        }
    }

    fn reserve_auto(&self, conns: &Connections, id: &str) -> Result<Option<Reservation>, String> {
        let mut policy = self.policy.lock().map_err(err)?;
        if policy.prefs.target() != Some(id) || policy.active.is_some() {
            return Ok(None);
        }
        let mut map = conns.0.lock().map_err(err)?;
        if conns.1.load(Ordering::Acquire) || !map.is_empty() {
            return Ok(None);
        }
        let result = reserve(&mut map, id)?;
        if let Some((token, _)) = &result {
            policy.active = Some((id.to_owned(), token.clone()));
        }
        Ok(result)
    }

    fn finish_auto(&self, token: &Arc<AtomicBool>) {
        if let Ok(mut policy) = self.policy.lock() {
            if policy
                .active
                .as_ref()
                .is_some_and(|(_, current)| Arc::ptr_eq(current, token))
            {
                policy.active = None;
            }
        }
    }
}

fn retry_delay(failures: u32) -> Duration {
    Duration::from_secs(5 * (1_u64 << failures.saturating_sub(1).min(3)))
        .min(Duration::from_secs(30))
}

fn run(app: AppHandle) {
    let conns = app.state::<Connections>();
    let state = app.state::<ReconnectState>();
    let mut last_target = None;
    let mut failures = 0_u32;
    let mut next = Instant::now();
    while !conns.1.load(Ordering::Acquire) {
        let target = state
            .policy
            .lock()
            .ok()
            .and_then(|p| p.prefs.target().map(str::to_owned));
        if target != last_target {
            failures = 0;
            next = Instant::now();
            last_target = target.clone();
        }
        if let Some(id) = target {
            let _ = cleanup_closed(&app, &id, None);
            let connected = conns
                .0
                .lock()
                .ok()
                .is_some_and(|map| map.get(&id).is_some_and(opened));
            if connected {
                failures = 0;
                next = Instant::now();
            } else if Instant::now() >= next {
                if let Ok(Some(reservation)) = state.reserve_auto(&conns, &id) {
                    let token = reservation.0.clone();
                    let _ = app.emit("connection-changed", ());
                    let result = connect_reserved(&app, id.clone(), reservation);
                    if result.is_ok() {
                        audio_recovery::recover_after_reconnect(&app, &id, &token);
                    }
                    state.finish_auto(&token);
                    if result.is_ok() {
                        failures = 0;
                    } else {
                        failures = failures.saturating_add(1);
                    }
                    next = Instant::now() + retry_delay(failures);
                    let _ = app.emit("connection-changed", ());
                }
            }
        }
        std::thread::park_timeout(Duration::from_secs(1));
    }
}

#[tauri::command]
pub(super) fn get_auto_reconnect(state: tauri::State<ReconnectState>) -> Result<bool, String> {
    state.enabled()
}

#[tauri::command]
pub(super) fn set_auto_reconnect(
    state: tauri::State<ReconnectState>,
    enabled: bool,
) -> Result<(), String> {
    state.set_enabled(enabled)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_enabled_but_never_guesses_a_device() {
        let prefs = Preferences::default();
        assert!(prefs.enabled);
        assert_eq!(prefs.target(), None);
    }

    #[test]
    fn only_last_success_is_target_and_manual_disconnect_suspends() {
        let mut prefs = Preferences::default();
        prefs.connected("first");
        prefs.connected("second");
        prefs.disconnected("first");
        assert_eq!(prefs.target(), Some("second"));
        prefs.disconnected("second");
        assert_eq!(prefs.target(), None);
        prefs.enabled = false;
        prefs.enabled = true;
        assert_eq!(prefs.target(), None);
        prefs.connected("first");
        assert_eq!(prefs.target(), Some("first"));
        prefs.enabled = false;
        assert_eq!(prefs.target(), None);
    }

    #[test]
    fn persisted_preferences_round_trip_and_replace_existing_file() {
        let dir = std::env::temp_dir().join(
            format!(
                "btd-reconnect-test-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            )
            .replace(['(', ')'], ""),
        );
        let path = dir.join("preferences.json");
        let mut prefs = Preferences::default();
        assert_eq!(load(&path), prefs);
        prefs.connected("device");
        save(&path, &prefs).unwrap();
        prefs.disconnected("device");
        prefs.enabled = false;
        save(&path, &prefs).unwrap();
        assert_eq!(load(&path), prefs);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn retry_backoff_is_bounded() {
        assert_eq!(retry_delay(0).as_secs(), 5);
        assert_eq!(retry_delay(1).as_secs(), 5);
        assert_eq!(retry_delay(2).as_secs(), 10);
        assert_eq!(retry_delay(3).as_secs(), 20);
        assert_eq!(retry_delay(100).as_secs(), 30);
    }

    #[test]
    fn disabled_or_suspended_policy_cannot_reserve_and_pending_auto_is_cancelled() {
        let dir = std::env::temp_dir().join(format!("btd-reconnect-policy-{}", std::process::id()));
        let state = ReconnectState::new(dir.join("preferences.json"));
        let conns = Connections::default();
        assert!(state.reserve_auto(&conns, "phone").unwrap().is_none());
        state.policy.lock().unwrap().prefs.connected("phone");
        let (token, _) = state.reserve_auto(&conns, "phone").unwrap().unwrap();
        assert!(state.reserve_auto(&conns, "phone").unwrap().is_none());
        state.set_enabled(false).unwrap();
        assert!(token.load(Ordering::Acquire));
        conns.0.lock().unwrap().clear();
        state.finish_auto(&token);
        assert!(state.reserve_auto(&conns, "phone").unwrap().is_none());
        state.set_enabled(true).unwrap();
        let (token, _) = state.reserve_auto(&conns, "phone").unwrap().unwrap();
        state.manual_disconnect("phone", &conns).unwrap();
        assert!(token.load(Ordering::Acquire));
        conns.0.lock().unwrap().clear();
        state.finish_auto(&token);
        assert!(state.reserve_auto(&conns, "phone").unwrap().is_none());
        fs::remove_dir_all(dir).unwrap();
    }
}
