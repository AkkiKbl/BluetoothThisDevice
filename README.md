# Bluetooth This Device

Turn your Windows PC into a Bluetooth speaker for your Android phone.

**Bluetooth This Device** is a small system-tray app built with Rust and
[Tauri v2](https://tauri.app). It connects to a paired Android phone over Bluetooth
and plays the phone's audio (music, videos, calls, anything) through the PC's speakers
or headphones.

## How it works

Windows can act as an A2DP audio *sink* (a Bluetooth speaker) through the WinRT
`Windows.Media.Audio.AudioPlaybackConnection` API. The Rust backend:

1. Lists paired devices that can stream audio to this PC
   (`AudioPlaybackConnection::GetDeviceSelector` + `DeviceInformation`).
2. On **Connect**, creates an `AudioPlaybackConnection` for the device, then calls
   `StartAsync` and `OpenAsync` so the phone sees the PC as an audio output.
3. Keeps the connection alive in app state until you press **Disconnect**.

The UI is a plain HTML/JS page in `ui/` that calls three Tauri commands:
`list_devices`, `connect_device`, `disconnect_device`.

## Features

- Lives in the system tray; closing the window hides it instead of quitting.
- Left-click the tray icon (or tray menu > Open devices) to see paired devices.
- One-click Connect / Disconnect with a live connection indicator.
- Auto-reconnects when the phone drops or goes out of range.
- **Clipboard sync (text):** copy on the PC and it appears on the phone, and the other way
  with the Android companion app in `android/` (see below).
- Tiny footprint, no Node build step.

## Requirements

- Windows 10 (version 2004) or Windows 11 with a Bluetooth adapter
- An Android phone paired with the PC
- WebView2 runtime (preinstalled on Windows 11)

## Usage

1. Pair the phone: Windows Settings > Bluetooth & devices > Add device.
2. Start **Bluetooth This Device**; click its tray icon.
3. Press **Connect** next to your phone.
4. Play audio on the phone. It comes out of the PC.
5. Quit from the tray menu (right-click the icon > Quit).

If connecting fails, make sure the phone's Bluetooth settings for the PC have
**Media audio** enabled and that the phone is in range.

## Install

Run the installer from `src-tauri/target/release/bundle/nsis/`
(`Bluetooth This Device_0.2.0_x64-setup.exe`).

## Build from source

```powershell
# one-time
cargo install tauri-cli --version "^2" --locked

cd src-tauri
cargo tauri dev      # run in development
cargo tauri build    # produce the installer
```

Rust (MSVC toolchain) and Visual Studio Build Tools are required.
To regenerate icons from `icon.png`: `cargo tauri icon ..\icon.png`.

## Project layout

```
bluetoothThisDevice/
  icon.png                source icon
  ui/                     window UI (no build step)
    index.html            markup
    css/styles.css        theme and components
    js/                   api.js (backend calls), devices.js, settings.js, toast.js, main.js
  src-tauri/              Windows app (Rust)
    src/main.rs           startup only
    src/state.rs          shared state
    src/config.rs         saved settings
    src/audio.rs          Bluetooth audio (A2DP sink) + auto-reconnect
    src/link.rs           Bluetooth data link (RFCOMM server)
    src/wire.rs           message framing (unit tested)
    src/clipboard.rs      two-way clipboard sync
    src/commands.rs       commands the UI calls
    src/tray.rs           tray icon and window behaviour
  android/                ClipLink companion app (Kotlin, open in Android Studio)
```

## Clipboard sync

Bluetooth has no clipboard profile, so the PC app runs a small data link (a Bluetooth serial
port) next to the audio connection, and the Android app **ClipLink** talks to it.

1. Pair the phone with the PC (Windows Settings > Bluetooth & devices).
2. Windows app: turn on **Sync clipboard with phone**.
3. Open `android/` in Android Studio, run it on the phone, choose your PC, and tap **Connect**.
4. Text copied on the PC now lands in the phone clipboard.
5. Phone to PC: Android blocks background clipboard reads, so send with the app's
   **Send clipboard to PC** button, the **Send to PC** Quick Settings tile (add it from the
   tile editor), or **Share > ClipLink**.

Sync is off by default, text only (up to 64 KB), and skips items that password managers
mark as excluded from clipboard monitoring.

Run the PC unit tests with `cargo test` in `src-tauri`.

## Limitations

- Windows only (relies on the WinRT audio playback connection API).
- Audio direction is phone to PC only; the PC does not send audio to the phone.

Contributor and CI builds use `cargo tauri build --no-sign`, so the maintainer's signing certificate is not required. Unsigned installers may trigger Windows security warnings. Pull requests are checked by GitHub Actions (format, clippy, tests and an unsigned build).

## License

Released under the [MIT License](LICENSE). Copyright (c) 2026 Akshay Kubal.
