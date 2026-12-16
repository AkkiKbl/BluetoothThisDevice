//! Shared application state, managed by Tauri and reachable from every module.

use std::{
    collections::{HashMap, HashSet},
    sync::{atomic::AtomicBool, Mutex},
};

use windows::{
    Devices::Bluetooth::Rfcomm::RfcommServiceProvider, Media::Audio::AudioPlaybackConnection,
    Networking::Sockets::StreamSocketListener, Storage::Streams::DataWriter,
};

#[derive(Default)]
pub struct AppState {
    // ----- audio (A2DP sink) -----
    /// Live audio connections keyed by device id. Closing one disconnects audio.
    pub live: Mutex<HashMap<String, AudioPlaybackConnection>>,
    /// Devices the user asked to keep connected (persisted across restarts).
    pub wanted: Mutex<HashSet<String>>,
    /// Devices that currently have a reconnect loop running.
    pub retrying: Mutex<HashSet<String>>,

    // ----- data link (RFCOMM) -----
    /// RFCOMM server; None when the data link is switched off.
    pub link: Mutex<Option<(RfcommServiceProvider, StreamSocketListener)>>,
    /// Writer for the currently connected phone on the data link, if any.
    pub peer: Mutex<Option<DataWriter>>,

    // ----- clipboard sync -----
    /// User wants clipboard text synced with the phone (persisted, off by default).
    pub clip_sync: AtomicBool,
    /// Last text synced in either direction; stops the two clipboards echoing each other.
    pub last_clip: Mutex<String>,

    // ----- discovery -----
    /// Watches for paired devices appearing or disappearing; rebuilt if it fails.
    pub watcher: Mutex<Option<crate::discovery::Watcher>>,

    // ----- lifecycle -----
    /// Set while the app is quitting so closing connections does not trigger reconnects.
    pub quitting: AtomicBool,
}

/// Turn any displayable error into the `String` that Tauri commands return.
pub fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}
