// Settings toggles: clipboard sync, data link, start with Windows.
import { api, listen } from './api.js';
import { toast } from './toast.js';

const $ = (id) => document.getElementById(id);

/**
 * Wire a checkbox to a get/set pair. If setting fails the checkbox flips back and
 * an error toast is shown. Returns a function that re-reads the real value.
 */
function bindToggle(input, { get, set, onChange }) {
  const sync = async () => {
    try {
      input.checked = await get();
    } catch (e) {
      toast(e);
    }
    onChange?.(input.checked);
  };
  input.onchange = async () => {
    try {
      await set(input.checked);
    } catch (e) {
      input.checked = !input.checked;
      toast(e);
    }
    onChange?.(input.checked);
  };
  sync();
  return sync;
}

function initClipboard() {
  const info = $('clipInfo');
  const idle = (on) => { info.textContent = on ? 'Copy text on either device' : 'Off'; };

  bindToggle($('clip'), {
    get: api.clipEnabled,
    set: async (on) => {
      await api.setClip(on);
      $('link').checked = on || $('link').checked; // sync needs the data link
    },
    onChange: idle,
  });
  listen('clip-sent', (e) => { info.textContent = 'Sent to phone: ' + e.payload; });
  listen('clip-received', (e) => { info.textContent = 'From phone: ' + e.payload; });
}

function initLink() {
  const info = $('linkInfo');
  const idle = (on) => { info.textContent = on ? 'Waiting for phone' : 'Off'; };

  bindToggle($('link'), { get: api.linkEnabled, set: api.setLink, onChange: idle });
  listen('link-status', (e) => {
    if ($('link').checked) info.textContent = e.payload === 'connected' ? 'Phone connected' : 'Waiting for phone';
  });
}

function initAutostart() {
  bindToggle($('autostart'), { get: api.autostartEnabled, set: api.setAutostart });
}

export function initSettings() {
  initClipboard();
  initLink();
  initAutostart();
}
