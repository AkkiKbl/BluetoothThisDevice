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
(`Bluetooth This Device_0.1.0_x64-setup.exe`).

## Build from source

```powershell
# one-time
cargo install tauri-cli --version "^2" --locked

cd src-tauri
cargo tauri dev      # run in development
cargo tauri build --no-sign # produce an unsigned contributor installer
```

The installed release supports **Start with Windows**. Debug builds cannot modify
startup registration, so development executables never replace the installed
app's login entry. Existing per-user startup paths are repaired on installation
and launch without overriding Windows Startup Apps approval.

Rust (MSVC toolchain) and Visual Studio Build Tools are required.
To regenerate icons from `icon.png`: `cargo tauri icon ..\icon.png`.

## Project layout

```
bluetoothThisDevice/
  icon.png              source icon
  ui/index.html         device list window
  src-tauri/
    src/main.rs         tray, window, WinRT audio connection
    tauri.conf.json     app and bundle config
    capabilities/       Tauri permissions
```

## Limitations

- Windows only (relies on the WinRT audio playback connection API).
- Audio direction is phone to PC only; the PC does not send audio to the phone.
- Connections are not restored automatically after the app restarts.

Contributor and CI builds use `cargo tauri build --no-sign` so the original signing certificate is not required. Official release builds can continue using `cargo tauri build` with the configured certificate and its private key. Unsigned installers may trigger Windows security warnings.

## License

Released under the [MIT License](LICENSE). Copyright (c) 2026 Akshay Kubal.
