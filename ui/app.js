const { invoke } = window.__TAURI__.core;
const list = document.getElementById('list');
const status = document.getElementById('status');
const actions = createActionMessages();
const refreshButton = document.getElementById('refresh');
const summaryDot = document.getElementById('summary-dot');
const summaryText = document.getElementById('summary-text');
const hint = document.getElementById('hint');
let eventMessage = '';
let discoveryMessage = '';
let startupMessage = '';
let reconnectMessage = '';
let devices = [];

function updateStatus() {
  const message = [actions.message(), startupMessage, reconnectMessage, discoveryMessage, eventMessage].filter(Boolean).join(' | ');
  status.textContent = message;
  status.hidden = !message;
}
function emptyState(message) {
  const node = document.createElement('div');
  node.className = 'empty-state';
  node.textContent = message;
  list.replaceChildren(node);
}
function render(nextDevices) {
  const focusedId = document.activeElement?.dataset.deviceId;
  devices = nextDevices;
  const connected = devices.filter(d => d.connected).length;
  summaryDot.classList.toggle('on', connected > 0);
  const connecting = devices.some(d => d.connecting);
  summaryText.textContent = connected ? connected + (connected === 1 ? ' device connected' : ' devices connected') : connecting ? 'Connecting...' : devices.length ? 'Ready to connect' : 'No paired devices';
  hint.textContent = connected ? 'Play audio on your phone to listen through this PC.' : 'Connect a paired phone to play its audio through this PC.';
  list.replaceChildren();
  discoveryMessage = '';
  if (!devices.length) {
    emptyState('No paired Bluetooth audio devices found. Pair a phone in Windows Bluetooth settings, then refresh.');
  }
  for (const d of devices) {
    const row = document.getElementById('device-template').content.firstElementChild.cloneNode(true);
    row.classList.toggle('connected', d.connected);
    const name = row.querySelector('.name');
    name.textContent = d.name;
    name.title = d.name;
    const busy = actions.isBusy(d.id);
    const cancel = d.connecting && !busy;
    row.querySelector('.dot').classList.toggle('on', d.connected);
    row.querySelector('.state-text').textContent = busy ? 'Please wait...' : cancel ? 'Connecting...' : d.connected ? 'Connected (audio)' : 'Not connected';
    const btn = row.querySelector('button');
    btn.textContent = busy ? (d.connected ? 'Disconnecting...' : 'Connecting...') : cancel ? 'Cancel' : d.connected ? 'Disconnect' : 'Connect';
    btn.disabled = busy;
    btn.dataset.deviceId = d.id;
    btn.setAttribute('aria-label', (cancel ? 'Cancel connection to ' : d.connected ? 'Disconnect ' : 'Connect ') + d.name);
    btn.onclick = async () => {
      if (actions.isBusy(d.id)) return;
      actions.begin(d.id, d.name + (cancel ? ': Cancelling...' : d.connected ? ': Disconnecting...' : ': Connecting...'));
      render(devices);
      let failure = '';
      try {
        await invoke(d.connected || cancel ? 'disconnect_device' : 'connect_device', { id: d.id });
      } catch (e) { failure = d.name + ': ' + String(e); }
      finally {
        actions.finish(d.id, failure);
        updateStatus();
        refresh();
      }
    };
    list.appendChild(row);
    if (focusedId === d.id && !busy) btn.focus({ preventScroll: true });
  }
  updateStatus();
}

const refresh = createRefreshQueue(async () => {
  try {
    render(await invoke('list_devices'));
  } catch (e) {
    devices = [];
    summaryDot.classList.remove('on');
    summaryText.textContent = 'Discovery unavailable';
    hint.textContent = 'Check Bluetooth and try refreshing the device list.';
    emptyState('Unable to find Bluetooth audio devices.');
    discoveryMessage = String(e);
    updateStatus();
  }
});
let visibleRefresh = null;
function refreshWithAnimation() {
  if (visibleRefresh) return visibleRefresh;
  refreshButton.disabled = true;
  refreshButton.setAttribute('aria-busy', 'true');
  list.setAttribute('aria-busy', 'true');
  const minimum = matchMedia('(prefers-reduced-motion: reduce)').matches ? 0 : 650;
  visibleRefresh = Promise.all([
    refresh(),
    new Promise(resolve => setTimeout(resolve, minimum))
  ]).finally(() => {
    refreshButton.disabled = false;
    refreshButton.setAttribute('aria-busy', 'false');
    list.setAttribute('aria-busy', 'false');
    visibleRefresh = null;
  });
  return visibleRefresh;
}

const requestRefresh = () => { refresh(); };
async function initialize() {
  for (const event of ['connection-changed', 'devices-changed']) {
    try { await window.__TAURI__.event.listen(event, requestRefresh); }
    catch (e) { eventMessage = String(e); updateStatus(); }
  }
  refresh();
}

const autostart = document.getElementById('autostart');
let startupWritable = false;
const startupHint = document.querySelector('label[for=autostart] .setting-hint');
const startup = createStartupController(
  async () => {
    const result = await invoke('get_startup');
    startupWritable = result.writable;
    startupHint.textContent = result.writable ? 'Run in the system tray' : 'Manage startup from the installed app or Windows';
    return result.enabled;
  },
  enabled => invoke('set_startup', { enabled }),
  state => {
    autostart.checked = state.checked;
    autostart.disabled = state.disabled || !startupWritable;
    startupMessage = state.message;
    updateStatus();
  }
);
autostart.onchange = () => startup.set(autostart.checked);
const autoReconnect = document.getElementById('auto-reconnect');
const reconnect = createStartupController(
  () => invoke('get_auto_reconnect'),
  enabled => invoke('set_auto_reconnect', { enabled }),
  state => {
    autoReconnect.checked = state.checked;
    autoReconnect.disabled = state.disabled;
    reconnectMessage = state.message;
    updateStatus();
  }
);
autoReconnect.onchange = () => reconnect.set(autoReconnect.checked);

refreshButton.onclick = () => {
  actions.clearErrors();
  updateStatus();
  refreshWithAnimation();
  startup.refresh();
  reconnect.refresh();
};

const settingsToggle = document.getElementById('settings-toggle');
const settingsPanel = document.getElementById('settings-panel');
const fitSettings = createSettingsSizer(height => invoke('resize_for_settings', { height }));
const shell = document.querySelector('.shell');
async function animateSettings(open) {
  if (matchMedia('(prefers-reduced-motion: reduce)').matches) return;
  const height = settingsPanel.getBoundingClientRect().height;
  const frames = [
    { height: '0px', opacity: 0, marginTop: '0px', paddingTop: '0px', paddingBottom: '0px', borderTopWidth: '0px', borderBottomWidth: '0px' },
    { height: height + 'px', opacity: 1, marginTop: '8px', paddingTop: '11px', paddingBottom: '11px', borderTopWidth: '1px', borderBottomWidth: '1px' }
  ];
  settingsPanel.classList.add('animating');
  try {
    await settingsPanel.animate(open ? frames : frames.reverse(), { duration: 220, easing: 'cubic-bezier(.2,.75,.25,1)' }).finished;
  } finally {
    settingsPanel.classList.remove('animating');
  }
}
settingsToggle.onclick = async () => {
  if (settingsToggle.disabled) return;
  settingsToggle.disabled = true;
  const currentHeight = window.innerHeight;
  const open = settingsPanel.hidden;
  settingsToggle.setAttribute('aria-expanded', String(open));
  document.body.classList.add('fitting-settings');
  settingsPanel.inert = true;
  try {
    if (open) {
      settingsPanel.classList.add('measuring');
      settingsPanel.hidden = false;
      try {
        await fitSettings(true, currentHeight, shell.getBoundingClientRect().height);
      } finally {
        settingsPanel.classList.remove('measuring');
      }
      await animateSettings(true);
    } else {
      await animateSettings(false);
      settingsPanel.hidden = true;
      await fitSettings(false, currentHeight, shell.getBoundingClientRect().height);
    }
  } catch (error) {
    console.warn('Could not resize settings:', error);
    settingsPanel.hidden = !open;
  } finally {
    settingsPanel.inert = !open;
    document.body.classList.remove('fitting-settings');
    settingsToggle.disabled = false;
  }
  if (open) { startup.refresh(); reconnect.refresh(); }
};

const appearanceToggle = document.getElementById('appearance-toggle');
const appearanceMenu = document.getElementById('appearance-menu');
const appearanceOptions = [...appearanceMenu.querySelectorAll('[data-appearance]')];
const iconPaths = {
  system: 'M3 4h18v13H3zM8 21h8m-4-4v4',
  light: 'M12 8a4 4 0 1 0 0 8 4 4 0 0 0 0-8M12 2v2m0 16v2M2 12h2m16 0h2M5 5l2 2m10 10 2 2M5 19l2-2M17 7l2-2',
  dark: 'M21 12.8A9 9 0 1 1 11.2 3 7 7 0 0 0 21 12.8Z'
};
let storage;
try { storage = window.localStorage; } catch {}
const appearance = createAppearanceController(storage, matchMedia('(prefers-color-scheme: dark)'), (mode, theme) => {
  document.documentElement.dataset.theme = theme;
  const label = 'Appearance: ' + mode[0].toUpperCase() + mode.slice(1);
  appearanceToggle.title = label;
  appearanceToggle.setAttribute('aria-label', label);
  document.getElementById('appearance-icon').setAttribute('d', iconPaths[mode]);
  for (const option of appearanceOptions) option.setAttribute('aria-pressed', String(option.dataset.appearance === mode));
});
function closeAppearance(restoreFocus = false) {
  appearanceMenu.hidden = true;
  appearanceToggle.setAttribute('aria-expanded', 'false');
  if (restoreFocus) appearanceToggle.focus();
}
appearanceToggle.onclick = () => {
  if (!appearanceMenu.hidden) { closeAppearance(); return; }
  appearanceMenu.hidden = false;
  appearanceToggle.setAttribute('aria-expanded', 'true');
  appearanceOptions.find(o => o.dataset.appearance === appearance.get()).focus();
};
for (const option of appearanceOptions) option.onclick = () => { appearance.set(option.dataset.appearance); closeAppearance(true); };
document.addEventListener('click', event => {
  if (!appearanceMenu.hidden && !event.target.closest('.appearance')) closeAppearance();
});
document.addEventListener('keydown', event => {
  if (appearanceMenu.hidden) return;
  if (event.key === 'Escape') { event.preventDefault(); closeAppearance(true); }
  if (['ArrowDown', 'ArrowUp', 'Home', 'End'].includes(event.key) && appearanceMenu.contains(document.activeElement)) {
    event.preventDefault();
    const index = appearanceOptions.indexOf(document.activeElement);
    const next = event.key === 'Home' ? 0 : event.key === 'End' ? appearanceOptions.length - 1 : (index + (event.key === 'ArrowDown' ? 1 : -1) + appearanceOptions.length) % appearanceOptions.length;
    appearanceOptions[next].focus();
  }
});
appearanceMenu.addEventListener('focusout', event => {
  if (event.relatedTarget && !appearanceMenu.contains(event.relatedTarget) && event.relatedTarget !== appearanceToggle) closeAppearance();
});
window.addEventListener('focus', () => { refresh(); startup.refresh(); reconnect.refresh(); });
setInterval(() => { if (!document.hidden) refresh(); }, 10000);
startup.refresh();
reconnect.refresh();
initialize();
