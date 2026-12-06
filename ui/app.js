const { invoke } = window.__TAURI__.core;
  const list = document.getElementById('list');
  const status = document.getElementById('status');
  const actions = createActionMessages();
  let eventMessage = '';
  let discoveryMessage = '';
  let startupMessage = '';
  function updateStatus() {
    status.textContent = [actions.message(), startupMessage, discoveryMessage, eventMessage].filter(Boolean).join(" | ");
  }
  function render(devices) {
    list.replaceChildren();
    discoveryMessage = devices.length ? '' : 'No paired Bluetooth audio devices found. Check that Bluetooth is on and the phone is paired.';
    for (const d of devices) {
      const row = document.createElement('div');
      row.className = 'row';
      row.innerHTML = '<span class="dot ' + (d.connected ? 'on' : '') +
                      '"></span><span class="name"></span><button></button>';
      row.querySelector('.name').textContent = d.name;
      const btn = row.querySelector('button');
      btn.textContent = actions.isBusy(d.id) ? 'Working...' : d.connected ? 'Disconnect' : 'Connect';
      btn.className = d.connected ? 'off' : '';
      btn.disabled = actions.isBusy(d.id);
      btn.onclick = async () => {
        if (actions.isBusy(d.id)) return;
        actions.begin(d.id, d.name + (d.connected ? ": Disconnecting..." : ": Connecting..."));
        btn.disabled = true;
        let failure = '';
        updateStatus();
        try {
          await invoke(d.connected ? 'disconnect_device' : 'connect_device', { id: d.id });

        } catch (e) { failure = d.name + ": " + String(e); }
        finally {
          actions.finish(d.id, failure);
          updateStatus();
          refresh();
        }
      };
      list.appendChild(row);
    }
    updateStatus();
  }
  const refresh = createRefreshQueue(async () => {
    try {
      render(await invoke('list_devices'));
    } catch (e) {
      list.replaceChildren();
      discoveryMessage = String(e);
      updateStatus();
    }
  });
  const requestRefresh = () => { refresh(); };
  async function initialize() {
    for (const event of ['connection-changed', 'devices-changed']) {
      try { await window.__TAURI__.event.listen(event, requestRefresh); }
      catch (e) { eventMessage = String(e); updateStatus(); }
    }
    refresh();
  }
  const autostart = document.getElementById('autostart');
  const startup = createStartupController(
    () => invoke('plugin:autostart|is_enabled'),
    value => invoke(value ? 'plugin:autostart|enable' : 'plugin:autostart|disable'),
    state => {
      autostart.checked = state.checked;
      autostart.disabled = state.disabled;
      startupMessage = state.message;
      updateStatus();
    }
  );
  autostart.onchange = () => startup.set(autostart.checked);
  document.getElementById('refresh').onclick = () => {
    actions.clearErrors();
    updateStatus();
    refresh();
    startup.refresh();
  };
  window.addEventListener('focus', () => { refresh(); startup.refresh(); });
  // Fallback refresh also retries a failed or aborted Windows device watcher.
  setInterval(() => { if (!document.hidden) refresh(); }, 10000);
  startup.refresh();
  initialize();
