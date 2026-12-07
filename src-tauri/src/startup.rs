//! Windows startup registration is per-user and owned by the installed app.
use serde::Serialize;
use std::{
    io,
    path::{Path, PathBuf},
};
use winreg::{
    enums::{KEY_READ, KEY_SET_VALUE, REG_BINARY},
    RegKey, RegValue, HKCU, HKLM,
};

const NAME: &str = "Bluetooth This Device";
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const UNINSTALL: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Bluetooth This Device";
const EXE: &str = "bluetooth-this-device.exe";

#[derive(Serialize)]
pub(super) struct StartupStatus {
    enabled: bool,
    writable: bool,
}

fn optional<T>(value: io::Result<T>) -> io::Result<Option<T>> {
    match value {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn registered(root: &RegKey, path: &str) -> io::Result<Option<String>> {
    optional(root.open_subkey(path).and_then(|key| key.get_value(NAME)))
}

fn approval_enabled(root: &RegKey, path: &str) -> io::Result<bool> {
    let approval = optional(
        root.open_subkey(path)
            .and_then(|key| key.get_raw_value(NAME)),
    )?;
    Ok(approval.is_none_or(|v| v.bytes.len() < 8 || v.bytes.iter().rev().take(8).all(|b| *b == 0)))
}

fn quoted_command(path: &Path) -> io::Result<String> {
    let path = path
        .to_str()
        .filter(|p| !p.contains('"') && !p.contains('\0'))
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "Invalid startup executable path",
            )
        })?;
    Ok(format!("\"{path}\""))
}

fn same_path(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a
            .to_string_lossy()
            .eq_ignore_ascii_case(&b.to_string_lossy()),
        _ => a
            .to_string_lossy()
            .eq_ignore_ascii_case(&b.to_string_lossy()),
    }
}

fn installed_path() -> io::Result<Option<PathBuf>> {
    let dir: Option<String> = optional(
        HKCU.open_subkey(UNINSTALL)
            .and_then(|key| key.get_value("InstallLocation")),
    )?;
    Ok(dir
        .map(|dir| PathBuf::from(dir.trim().trim_matches('"')).join(EXE))
        .filter(|path| path.is_file()))
}

struct Target {
    path: PathBuf,
    installed: bool,
}

// Debug builds must never replace a user's login executable. A portable
// release also must not steal startup registration from an installed copy.
fn target_for(current: PathBuf, installed: Option<PathBuf>, debug: bool) -> Option<Target> {
    if debug {
        return None;
    }
    if let Some(path) = installed {
        return same_path(&current, &path).then_some(Target {
            path: current,
            installed: true,
        });
    }
    Some(Target {
        path: current,
        installed: false,
    })
}

fn target() -> io::Result<Option<Target>> {
    Ok(target_for(
        std::env::current_exe()?,
        installed_path()?,
        cfg!(debug_assertions),
    ))
}

fn repair_existing(root: &RegKey, run: &str, target: &Target) -> io::Result<()> {
    let Some(value) = registered(root, run)? else {
        return Ok(());
    };
    let command = quoted_command(&target.path)?;
    // Only an installed copy can migrate a stale registration from another
    // location. A portable release may repair quoting for its own path.
    let previous = Path::new(value.trim().trim_matches('"'));
    if value != command && (target.installed || same_path(previous, &target.path)) {
        root.open_subkey_with_flags(run, KEY_READ | KEY_SET_VALUE)?
            .set_value(NAME, &command)?;
    }
    // Do not touch StartupApproved: a user may have disabled this app in
    // Windows Settings or Task Manager despite the Run entry still existing.
    Ok(())
}

fn set_user_startup(
    root: &RegKey,
    run: &str,
    approved: &str,
    path: &Path,
    enabled: bool,
) -> io::Result<()> {
    if enabled {
        let command = quoted_command(path)?;
        root.create_subkey(run)?.0.set_value(NAME, &command)?;
        // An explicit enable in the app may re-enable a Windows-disabled
        // startup entry, matching the previous autostart plugin behavior.
        root.create_subkey(approved)?.0.set_raw_value(
            NAME,
            &RegValue {
                vtype: REG_BINARY,
                bytes: vec![2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0].into(),
            },
        )?;
    } else {
        optional(
            root.open_subkey_with_flags(run, KEY_SET_VALUE)
                .and_then(|key| key.delete_value(NAME)),
        )?;
    }
    Ok(())
}

pub(super) fn repair_on_launch() -> io::Result<()> {
    if let Some(target) = target()? {
        repair_existing(HKCU, RUN, &target)?;
    }
    Ok(())
}

#[tauri::command]
pub(super) fn get_startup() -> Result<StartupStatus, String> {
    let machine = registered(HKLM, RUN).map_err(super::err)?.is_some();
    let user = registered(HKCU, RUN).map_err(super::err)?.is_some();
    let enabled = (user && approval_enabled(HKCU, APPROVED).map_err(super::err)?)
        || (machine && approval_enabled(HKLM, APPROVED).map_err(super::err)?);
    Ok(StartupStatus {
        enabled,
        writable: !machine && target().map_err(super::err)?.is_some(),
    })
}

#[tauri::command]
pub(super) fn set_startup(enabled: bool) -> Result<(), String> {
    if registered(HKLM, RUN).map_err(super::err)?.is_some() {
        return Err(
            "Startup is managed by a machine-wide registration. Change it in Windows Startup Apps."
                .into(),
        );
    }
    let target = target().map_err(super::err)?.ok_or(
        "Change startup settings from the installed release, not a development or secondary copy.",
    )?;
    set_user_startup(HKCU, RUN, APPROVED, &target.path, enabled).map_err(super::err)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    static COUNT: AtomicU32 = AtomicU32::new(0);

    struct TestRegistry(String, RegKey);
    impl TestRegistry {
        fn new() -> Self {
            let name = format!(
                r"Software\BluetoothThisDeviceTests\{}-{}",
                std::process::id(),
                COUNT.fetch_add(1, Ordering::Relaxed)
            );
            let key = HKCU.create_subkey(&name).unwrap().0;
            Self(name, key)
        }
    }
    impl Drop for TestRegistry {
        fn drop(&mut self) {
            let _ = HKCU.delete_subkey_all(&self.0);
        }
    }

    #[test]
    fn debug_and_secondary_release_cannot_register_at_login() {
        let release =
            PathBuf::from(r"C:\Program Files\Bluetooth This Device\bluetooth-this-device.exe");
        let debug = PathBuf::from(r"D:\project\target\debug\bluetooth-this-device.exe");
        assert!(target_for(debug.clone(), Some(release.clone()), true).is_none());
        assert!(target_for(debug.clone(), None, true).is_none());
        assert!(target_for(debug, Some(release.clone()), false).is_none());
        assert!(
            target_for(release.clone(), Some(release.clone()), false)
                .unwrap()
                .installed
        );
        assert!(!target_for(release, None, false).unwrap().installed);
    }

    #[test]
    fn migration_repairs_existing_path_without_enabling_disabled_startup() {
        let reg = TestRegistry::new();
        let target = Target {
            path: PathBuf::from(
                r"C:\Program Files\Bluetooth This Device\bluetooth-this-device.exe",
            ),
            installed: true,
        };
        repair_existing(&reg.1, RUN, &target).unwrap();
        assert!(registered(&reg.1, RUN).unwrap().is_none());
        reg.1
            .create_subkey(RUN)
            .unwrap()
            .0
            .set_value(NAME, &r"D:\target\debug\bluetooth-this-device.exe ")
            .unwrap();
        let disabled = vec![3, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8];
        reg.1
            .create_subkey(APPROVED)
            .unwrap()
            .0
            .set_raw_value(
                NAME,
                &RegValue {
                    vtype: REG_BINARY,
                    bytes: disabled.clone().into(),
                },
            )
            .unwrap();
        repair_existing(&reg.1, RUN, &target).unwrap();
        assert_eq!(
            registered(&reg.1, RUN).unwrap().unwrap(),
            quoted_command(&target.path).unwrap()
        );
        assert_eq!(
            reg.1
                .open_subkey(APPROVED)
                .unwrap()
                .get_raw_value(NAME)
                .unwrap()
                .bytes,
            disabled
        );
        assert!(!approval_enabled(&reg.1, APPROVED).unwrap());
    }

    #[test]
    fn explicit_enable_quotes_paths_and_disable_is_idempotent() {
        let reg = TestRegistry::new();
        let path = Path::new(r"C:\Program Files\Bluetooth This Device\bluetooth-this-device.exe");
        set_user_startup(&reg.1, RUN, APPROVED, path, true).unwrap();
        assert_eq!(
            registered(&reg.1, RUN).unwrap().unwrap(),
            format!("\"{}\"", path.display())
        );
        assert!(approval_enabled(&reg.1, APPROVED).unwrap());
        set_user_startup(&reg.1, RUN, APPROVED, path, false).unwrap();
        set_user_startup(&reg.1, RUN, APPROVED, path, false).unwrap();
        assert!(registered(&reg.1, RUN).unwrap().is_none());
    }
}
