/* Coalesce refresh bursts and never overlap device enumeration requests. */
function createRefreshQueue(run) {
  let active = null;
  let requested = false;
  return function refresh() {
    requested = true;
    if (active) return active;
    active = Promise.resolve().then(async () => {
      try {
        while (requested) {
          requested = false;
          await run();
        }
      } finally {
        active = null;
      }
    });
    return active;
  };
}
function createActionMessages() {
  const pending = new Map();
  const errors = new Map();
  return {
    isBusy: id => pending.has(id),
    begin(id, message) { errors.delete(id); pending.set(id, message); },
    finish(id, error = '') { pending.delete(id); if (error) errors.set(id, error); },
    clearErrors() { errors.clear(); },
    message() { return [...errors.values(), ...pending.values()].join(' | '); }
  };
}

// A failed read keeps the toggle disabled until a subsequent refresh succeeds.
function createStartupController(read, write, render) {
  let active = null;
  let known = false;
  let checked = false;
  function run(change) {
    if (active) return active;
    render({ checked: change === undefined ? checked : change, disabled: true, message: '' });
    active = Promise.resolve().then(async () => {
      let failure = '';
      if (change !== undefined) {
        try { await write(change); } catch (e) { failure = String(e); }
      }
      try { checked = await read(); known = true; }
      catch (e) { known = false; failure = [failure, String(e)].filter(Boolean).join(' | '); }
      finally {
        active = null;
        render({ checked, disabled: !known, message: failure });
      }
    });
    return active;
  }
  return {
    refresh: () => run(undefined),
    set: value => known && !active ? run(value) : active || Promise.resolve()
  };
}
if (typeof module !== 'undefined') module.exports = { createRefreshQueue, createActionMessages, createStartupController };
