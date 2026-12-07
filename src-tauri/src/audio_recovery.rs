//! Repair the Windows A2DP render session after an automatic reconnect.
//! This is deliberately a one-shot operation, not a silence watchdog.
use super::*;
use windows::{
    core::{Interface, PCWSTR, PWSTR},
    Win32::{
        Devices::DeviceAndDriverInstallation::{
            CM_Get_Child, CM_Get_Device_IDW, CM_Get_Device_ID_Size, CM_Get_Sibling,
            CM_Locate_DevNodeW, CM_LOCATE_DEVNODE_NORMAL, CR_SUCCESS,
        },
        Media::Audio::{
            eRender, AudioSessionStateActive, Endpoints::IAudioMeterInformation,
            IAudioSessionControl, IAudioSessionControl2, IAudioSessionManager2,
            IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
        },
        System::Com::{
            CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
            COINIT_MULTITHREADED,
        },
    },
};

// WinRT exposes a device-interface path; the capture endpoint's PnP parent
// exposes the corresponding device-instance path. Do not match friendly names.
fn bluetooth_parent(interface_id: &str) -> Option<String> {
    let parts: Vec<_> = interface_id.strip_prefix(r"\\?\")?.split('#').collect();
    if parts.len() != 4
        || !parts[0].eq_ignore_ascii_case("BTHENUM")
        || !parts[3].to_ascii_lowercase().ends_with(r"\snk")
    {
        return None;
    }
    Some(parts[..3].join(r"\"))
}

fn capture_guid(endpoint: &str) -> Option<&str> {
    let (prefix, guid) = endpoint.rsplit_once('.')?;
    if prefix != "{0.0.1.00000000}"
        || guid.len() != 38
        || !guid.starts_with('{')
        || !guid.ends_with('}')
    {
        return None;
    }
    Some(guid)
}

fn matches_session(identifier: &str, capture: &str) -> bool {
    // The Windows Audio service identifies the A2DP forwarding session by
    // its capture endpoint GUID in the final %b component.
    let Some((prefix, suffix)) = identifier.rsplit_once("%b") else {
        return false;
    };
    prefix
        .to_ascii_lowercase()
        .ends_with(r"\windows\system32\svchost.exe")
        && suffix.eq_ignore_ascii_case(capture)
}

fn eligible(active: bool, muted: bool, volume: f32) -> bool {
    active && !muted && volume.is_finite() && volume > 0.0
}

struct Com;
impl Com {
    fn initialize() -> windows::core::Result<Self> {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        }
        Ok(Self)
    }
}
impl Drop for Com {
    fn drop(&mut self) {
        unsafe {
            CoUninitialize();
        }
    }
}

// Core Audio strings are allocated with CoTaskMemAlloc.
fn take_string(value: PWSTR) -> windows::core::Result<String> {
    unsafe {
        let result = value.to_string();
        CoTaskMemFree(Some(value.0.cast()));
        Ok(result?)
    }
}

// The A2DP sink capture endpoint is hidden from IMMDeviceEnumerator on
// some Windows builds. Traverse the exact Bluetooth PnP device's children
// instead, including its hidden software audio endpoint.
fn find_capture(parent: &str) -> Option<String> {
    let path: Vec<u16> = parent.encode_utf16().chain(Some(0)).collect();
    let mut node = 0;
    let mut child = 0;
    unsafe {
        if CM_Locate_DevNodeW(&mut node, PCWSTR(path.as_ptr()), CM_LOCATE_DEVNODE_NORMAL)
            != CR_SUCCESS
            || CM_Get_Child(&mut child, node, 0) != CR_SUCCESS
        {
            return None;
        }
        let mut matches = Vec::new();
        loop {
            let mut len = 0;
            if CM_Get_Device_ID_Size(&mut len, child, 0) == CR_SUCCESS {
                let mut buffer = vec![0; len as usize + 1];
                if CM_Get_Device_IDW(child, &mut buffer, 0) == CR_SUCCESS {
                    if let Some(end) = buffer.iter().position(|c| *c == 0) {
                        if let Ok(id) = String::from_utf16(&buffer[..end]) {
                            if let Some(endpoint) =
                                id.to_ascii_lowercase().strip_prefix(r"swd\mmdevapi\")
                            {
                                if let Some(guid) = capture_guid(endpoint) {
                                    matches.push(guid.to_owned());
                                }
                            }
                        }
                    }
                }
            }
            let mut sibling = 0;
            if CM_Get_Sibling(&mut sibling, child, 0) != CR_SUCCESS {
                break;
            }
            child = sibling;
        }
        if matches.len() == 1 {
            matches.pop()
        } else {
            None
        }
    }
}

fn find_session(
    enumerator: &IMMDeviceEnumerator,
    capture: &str,
) -> windows::core::Result<Option<IAudioSessionControl>> {
    unsafe {
        let endpoints = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        let mut matches = Vec::new();
        for i in 0..endpoints.GetCount()? {
            let Ok(endpoint) = endpoints.Item(i) else {
                continue;
            };
            let Ok(manager) = endpoint.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else {
                continue;
            };
            let Ok(sessions) = manager.GetSessionEnumerator() else {
                continue;
            };
            let Ok(count) = sessions.GetCount() else {
                continue;
            };
            for j in 0..count {
                let Ok(session) = sessions.GetSession(j) else {
                    continue;
                };
                if session.GetState().ok() != Some(AudioSessionStateActive) {
                    continue;
                }
                let Ok(control) = session.cast::<IAudioSessionControl2>() else {
                    continue;
                };
                let Ok(identifier) = control.GetSessionIdentifier().and_then(take_string) else {
                    continue;
                };
                if matches_session(&identifier, capture) {
                    matches.push(session);
                }
            }
        }
        // Never touch ambiguous sessions, other devices or other apps.
        Ok(if matches.len() == 1 {
            matches.pop()
        } else {
            None
        })
    }
}

fn still_connected(app: &AppHandle, id: &str, generation: &Arc<AtomicBool>) -> bool {
    let conns = app.state::<Connections>();
    if generation.load(Ordering::Acquire) || conns.1.load(Ordering::Acquire) {
        return false;
    }
    conns.0.lock().ok().is_some_and(|map| {
        matches!(map.get(id), Some(Entry::Live(live)) if Arc::ptr_eq(&live.generation, generation)
            && live.conn.State().ok() == Some(AudioPlaybackConnectionState::Opened))
    })
}

fn recover(
    app: &AppHandle,
    id: &str,
    generation: &Arc<AtomicBool>,
) -> windows::core::Result<&'static str> {
    let Some(parent) = bluetooth_parent(id) else {
        return Ok("unsupported endpoint identity");
    };
    let _com = Com::initialize()?;
    let enumerator: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
    let deadline = Instant::now() + Duration::from_secs(8);
    // Allow the Windows audio service to create its forwarding session after OpenAsync.
    let session = loop {
        if !still_connected(app, id, generation) {
            return Ok("cancelled");
        }
        if let Some(capture) = find_capture(&parent) {
            if let Some(session) = find_session(&enumerator, &capture)? {
                break session;
            }
        }
        if Instant::now() >= deadline {
            return Ok("no unique active forwarding session");
        }
        std::thread::sleep(Duration::from_millis(250));
    };
    let volume = session.cast::<ISimpleAudioVolume>()?;
    let meter = session.cast::<IAudioMeterInformation>()?;
    unsafe {
        for _ in 0..10 {
            if !still_connected(app, id, generation) {
                return Ok("cancelled");
            }
            if !eligible(
                session.GetState()? == AudioSessionStateActive,
                volume.GetMute()?.as_bool(),
                volume.GetMasterVolume()?,
            ) {
                return Ok("session inactive or intentionally muted");
            }
            if meter.GetPeakValue()? != 0.0 {
                return Ok("audio already flowing");
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        // Recheck before changing the session. Only the mute bit is changed,
        // never endpoint/master/session volume.
        if !still_connected(app, id, generation) {
            return Ok("cancelled");
        }
        if !eligible(
            session.GetState()? == AudioSessionStateActive,
            volume.GetMute()?.as_bool(),
            volume.GetMasterVolume()?,
        ) {
            return Ok("session inactive or intentionally muted");
        }
        if meter.GetPeakValue()? != 0.0 {
            return Ok("audio already flowing");
        }
        // One bounded pulse per successful automatic reconnect. Even if the
        // device disconnects during the pulse, restore the original mute bit
        // on this exact session instance, not a newly created session.
        volume.SetMute(true, std::ptr::null())?;
        std::thread::sleep(Duration::from_secs(1));
        volume.SetMute(false, std::ptr::null())?;
    }
    Ok("silent forwarding session refreshed")
}

pub(super) fn recover_after_reconnect(app: &AppHandle, id: &str, generation: &Arc<AtomicBool>) {
    match recover(app, id, generation) {
        Ok(outcome) => eprintln!("Bluetooth audio recovery: {outcome}"),
        Err(error) => eprintln!("Bluetooth audio recovery unavailable: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Read-only native integration probe; run explicitly on a connected phone.
    #[test]
    #[ignore = "requires a connected Windows A2DP phone"]
    fn live_forwarding_session_is_resolved() {
        let id = std::env::var("BTD_AUDIO_RECOVERY_TEST_DEVICE")
            .expect("supply the connected WinRT device ID");
        let parent = bluetooth_parent(&id).expect("Bluetooth sink interface");
        let capture = find_capture(&parent).expect("unique hidden capture endpoint");
        let _com = Com::initialize().unwrap();
        let enumerator: IMMDeviceEnumerator =
            unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).unwrap() };
        let session = find_session(&enumerator, &capture)
            .unwrap()
            .expect("unique active forwarding session");
        let volume = session.cast::<ISimpleAudioVolume>().unwrap();
        let meter = session.cast::<IAudioMeterInformation>().unwrap();
        unsafe {
            eprintln!(
                "Resolved exact A2DP forwarding session; mute={}, volume={}, peak={}",
                volume.GetMute().unwrap().as_bool(),
                volume.GetMasterVolume().unwrap(),
                meter.GetPeakValue().unwrap()
            );
        }
    }

    #[test]
    fn maps_only_bluetooth_sink_interfaces_to_exact_parent() {
        let id = r"\\?\BTHENUM#{0000110a-0000-1000-8000-00805f9b34fb}_VID&0001001d_PID&0000#b&123&0&ABC_C00000000#{6994ad04-93ef-11d0-a3cc-00a0c9223196}\SNK";
        assert_eq!(
            bluetooth_parent(id).as_deref(),
            Some(
                r"BTHENUM\{0000110a-0000-1000-8000-00805f9b34fb}_VID&0001001d_PID&0000\b&123&0&ABC_C00000000"
            )
        );
        assert!(bluetooth_parent(&id.replace(r"\SNK", r"\SRC")).is_none());
        assert!(bluetooth_parent("not an interface").is_none());
    }

    #[test]
    fn matches_only_the_capture_guid_and_windows_audio_service() {
        let guid = "{2178EFD2-4BDC-4F91-A6AD-285CDF14E00A}";
        let endpoint = format!("{{0.0.1.00000000}}.{guid}");
        assert_eq!(capture_guid(&endpoint), Some(guid));
        assert!(capture_guid(&endpoint.replace("0.0.1.", "0.0.0.")).is_none());
        let id =
            format!(r"{{render}}|\Device\HarddiskVolume10\Windows\System32\svchost.exe%b{guid}");
        assert!(matches_session(&id, &guid.to_ascii_lowercase()));
        assert!(!matches_session(&id, "{other}"));
        assert!(!matches_session(
            &id.replace("svchost.exe", "other.exe"),
            guid
        ));
        assert!(!matches_session(&(id + "extra"), guid));
    }

    #[test]
    fn skips_muted_inactive_and_zero_volume_sessions() {
        assert!(eligible(true, false, 0.5));
        assert!(!eligible(false, false, 0.5));
        assert!(!eligible(true, true, 0.5));
        assert!(!eligible(true, false, 0.0));
        assert!(!eligible(true, false, f32::NAN));
    }
}
