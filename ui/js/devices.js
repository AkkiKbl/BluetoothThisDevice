// Paired-device list: header summary, device cards and their Connect/Disconnect buttons.
import { api, listen } from './api.js';
import { toast } from './toast.js';

const list = document.getElementById('list');
const summary = document.getElementById('summary');
const refreshBtn = document.getElementById('refresh');

const PHONE_ICON =
  '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" ' +
  'stroke-linecap="round" stroke-linejoin="round"><rect x="7" y="2.5" width="10" height="19" rx="2.5"/>' +
  '<path d="M11 18.5h2"/></svg>';

const escapeHtml = (s) => s.replace(/[&<>]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;' }[c]));

function renderEmpty() {
  list.innerHTML =
    '<div class="empty"><h2>No paired devices found</h2>' +
    'Pair your Android phone with this PC first:' +
    '<ol><li>Open Windows Settings &gt; Bluetooth &amp; devices</li>' +
    '<li>Add your phone</li><li>Come back and press refresh</li></ol></div>';
}

function renderSummary(devices) {
  const connected = devices.filter((d) => d.connected);
  summary.innerHTML = connected.length
    ? '<b>Connected</b> to ' + escapeHtml(connected.map((d) => d.name).join(', '))
    : 'Not connected';
}

function deviceCard(d) {
  const waiting = d.wanted && !d.connected;
  const active = d.connected || waiting;

  const el = document.createElement('div');
  el.className = 'card ' + (d.connected ? 'on' : waiting ? 'wait' : '');
  el.innerHTML =
    '<div class="avatar">' + PHONE_ICON + '<span class="dot"></span></div>' +
    '<div class="info"><div class="name"></div><div class="state"></div></div>' +
    '<button class="action"></button>';
  el.querySelector('.name').textContent = d.name;
  el.querySelector('.state').textContent = d.connected
    ? 'Connected - audio plays on this PC'
    : waiting ? 'Reconnecting automatically...' : 'Not connected';

  const btn = el.querySelector('button');
  btn.textContent = d.connected ? 'Disconnect' : waiting ? 'Stop' : 'Connect';
  if (active) btn.classList.add('ghost');
  btn.onclick = async () => {
    btn.disabled = true;
    btn.textContent = active ? 'Stopping...' : 'Connecting...';
    try {
      await (active ? api.disconnect(d.id) : api.connect(d.id));
    } catch (e) {
      toast(e);
    }
    refresh();
  };
  return el;
}

// Events can arrive in bursts. Never run two refreshes at once; if more events arrive
// during one, run exactly one more afterwards.
let refreshing = false;
let again = false;

export async function refresh() {
  if (refreshing) {
    again = true;
    return;
  }
  refreshing = true;
  refreshBtn.classList.add('spin');
  try {
    const devices = await api.listDevices();
    renderSummary(devices);
    if (!devices.length) return renderEmpty();
    list.replaceChildren(...devices.map(deviceCard));
  } catch (e) {
    summary.textContent = 'Could not read devices';
    toast(e);
  } finally {
    setTimeout(() => refreshBtn.classList.remove('spin'), 300);
    refreshing = false;
    if (again) {
      again = false;
      refresh();
    }
  }
}

export function initDevices() {
  refreshBtn.onclick = refresh;
  refresh();
  // The backend signals when a phone connects, disconnects or goes out of range.
  listen('devices-changed', refresh);
}
