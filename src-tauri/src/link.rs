//! Bluetooth data link: an RFCOMM (serial port) server the phone connects to.
//!
//! It is a separate channel from the audio connection, so a problem here can
//! never drop audio. It advertises the standard Serial Port service, which both
//! the Android companion app and any phone terminal app can use.

use tauri::{AppHandle, Emitter, Manager};
use windows::{
    core::{Ref, HSTRING},
    Devices::Bluetooth::Rfcomm::{RfcommServiceId, RfcommServiceProvider},
    Foundation::TypedEventHandler,
    Networking::Sockets::{
        SocketProtectionLevel, StreamSocket, StreamSocketListener,
        StreamSocketListenerConnectionReceivedEventArgs,
    },
    Storage::Streams::{DataReader, DataWriter, InputStreamOptions},
};

use crate::{
    clipboard,
    state::{err, AppState},
    wire,
};

pub fn is_running(app: &AppHandle) -> bool {
    app.state::<AppState>().link.lock().unwrap().is_some()
}

/// Start advertising and accepting phone connections (blocking WinRT calls).
pub fn start(app: &AppHandle) -> Result<(), String> {
    let st = app.state::<AppState>();
    if st.link.lock().unwrap().is_some() {
        return Ok(());
    }
    let id = RfcommServiceId::SerialPort().map_err(err)?;
    let provider = RfcommServiceProvider::CreateAsync(&id)
        .map_err(err)?
        .get()
        .map_err(err)?;
    let listener = StreamSocketListener::new().map_err(err)?;

    let handle = app.clone();
    listener
        .ConnectionReceived(&TypedEventHandler::new(
            move |_: Ref<StreamSocketListener>,
                  args: Ref<StreamSocketListenerConnectionReceivedEventArgs>| {
                if let Some(a) = args.as_ref() {
                    if let Ok(sock) = a.Socket() {
                        let h = handle.clone();
                        std::thread::spawn(move || session(h, sock));
                    }
                }
                Ok(())
            },
        ))
        .map_err(err)?;

    let name = provider
        .ServiceId()
        .map_err(err)?
        .AsString()
        .map_err(err)?;
    listener
        .BindServiceNameWithProtectionLevelAsync(
            &name,
            SocketProtectionLevel::BluetoothEncryptionAllowNullAuthentication,
        )
        .map_err(err)?
        .get()
        .map_err(err)?;
    provider.StartAdvertising(&listener).map_err(err)?;
    *st.link.lock().unwrap() = Some((provider, listener));
    Ok(())
}

pub fn stop(app: &AppHandle) {
    let taken = app.state::<AppState>().link.lock().unwrap().take();
    if let Some((provider, listener)) = taken {
        let _ = provider.StopAdvertising();
        let _ = listener.Close();
    }
}

/// Send text to the connected phone. Returns false if no phone is connected or the write fails.
pub fn send(app: &AppHandle, text: &str) -> bool {
    let st = app.state::<AppState>();
    let guard = st.peer.lock().unwrap();
    let Some(w) = guard.as_ref() else { return false };
    write_line(w, &wire::encode(text)).is_ok()
}

fn write_line(w: &DataWriter, encoded: &str) -> windows::core::Result<()> {
    w.WriteString(&HSTRING::from(format!("{encoded}\n")))?;
    w.StoreAsync()?.get()?;
    Ok(())
}

/// One phone connection: read messages until it closes.
fn session(app: AppHandle, sock: StreamSocket) {
    let run = || -> windows::core::Result<()> {
        let reader = DataReader::CreateDataReader(&sock.InputStream()?)?;
        reader.SetInputStreamOptions(InputStreamOptions::Partial)?;
        let writer = DataWriter::CreateDataWriter(&sock.OutputStream()?)?;
        *app.state::<AppState>().peer.lock().unwrap() = Some(writer.clone());
        let _ = app.emit("link-status", "connected");

        let mut lines = wire::LineBuffer::default();
        loop {
            let n = reader.LoadAsync(4096)?.get()?;
            if n == 0 {
                break;
            }
            let mut chunk = vec![0u8; n as usize];
            reader.ReadBytes(&mut chunk)?;
            for text in lines.push(&chunk) {
                handle_message(&app, &writer, text)?;
            }
        }
        Ok(())
    };
    let _ = run();
    *app.state::<AppState>().peer.lock().unwrap() = None;
    let _ = app.emit("link-status", "disconnected");
}

fn handle_message(app: &AppHandle, writer: &DataWriter, text: String) -> windows::core::Result<()> {
    let _ = app.emit("link-message", text.clone());
    if clipboard::is_enabled(app) {
        // Clipboard sync on: whatever the phone sends becomes the PC clipboard.
        clipboard::apply_phone_text(app, &text);
    } else {
        // Test mode: echo back so the round trip can be checked from the phone.
        // Hold the peer lock so this does not interleave with a clipboard send.
        let st = app.state::<AppState>();
        let _guard = st.peer.lock().unwrap();
        write_line(writer, &wire::encode(&format!("ack: {text}")))?;
    }
    Ok(())
}
