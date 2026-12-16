// The only module that talks to the Rust backend. Everything else goes through `api`.
const { invoke } = window.__TAURI__.core;
export const { listen } = window.__TAURI__.event;

export const api = {
  // audio devices
  listDevices: () => invoke('list_devices'),
  connect: (id) => invoke('connect_device', { id }),
  disconnect: (id) => invoke('disconnect_device', { id }),

  // data link
  linkEnabled: () => invoke('link_enabled'),
  setLink: (enabled) => invoke('link_set', { enabled }),

  // clipboard sync
  clipEnabled: () => invoke('clip_enabled'),
  setClip: (enabled) => invoke('clip_set', { enabled }),

  // start with Windows (autostart plugin)
  autostartEnabled: () => invoke('plugin:autostart|is_enabled'),
  setAutostart: (on) => invoke(on ? 'plugin:autostart|enable' : 'plugin:autostart|disable'),
};
