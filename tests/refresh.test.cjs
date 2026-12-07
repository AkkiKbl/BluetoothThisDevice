const test = require('node:test');
const assert = require('node:assert/strict');
const { createRefreshQueue } = require('../ui/refresh.js');

test('refresh events during enumeration trigger one follow-up without overlap', async () => {
  let count = 0, concurrent = 0, peak = 0, release;
  const refresh = createRefreshQueue(async () => {
    count++;
    peak = Math.max(peak, ++concurrent);
    if (count === 1) await new Promise(resolve => { release = resolve; });
    concurrent--;
  });
  const initial = refresh();
  await Promise.resolve();
  for (let i = 0; i < 20; i++) assert.equal(refresh(), initial);
  release();
  await initial;
  assert.equal(count, 2);
  assert.equal(peak, 1);
});
test('refresh queue can recover after failure', async () => {
  let count = 0;
  const refresh = createRefreshQueue(async () => { if (++count === 1) throw Error('failed'); });
  await assert.rejects(refresh(), /failed/);
  await refresh();
  assert.equal(count, 2);
});
test('same-tick events coalesce', async () => {
  let count = 0;
  const refresh = createRefreshQueue(async () => { count++; });
  await Promise.all([refresh(), refresh(), refresh()]);
  assert.equal(count, 1);
});

test('one device completing does not erase another device error or progress', () => {
  const { createActionMessages } = require('../ui/refresh.js');
  const messages = createActionMessages();
  messages.begin('a', 'A connecting');
  messages.begin('b', 'B connecting');
  messages.finish('a', 'A failed');
  assert.equal(messages.isBusy('b'), true);
  assert.match(messages.message(), /A failed.*B connecting/);
  messages.finish('b');
  assert.equal(messages.message(), 'A failed');
  messages.clearErrors();
  assert.equal(messages.message(), '');
});

test('startup read failure recovers on refresh and failed write re-reads state', async () => {
  const { createStartupController } = require('../ui/refresh.js');
  let reads = 0, writes = 0, state;
  const controller = createStartupController(
    async () => { if (++reads === 1) throw Error('read failed'); return false; },
    async () => { writes++; throw Error('write failed'); },
    next => { state = next; }
  );
  await controller.refresh();
  assert.equal(state.disabled, true);
  await controller.set(true);
  assert.equal(writes, 0);
  await controller.refresh();
  assert.equal(state.disabled, false);
  assert.equal(state.checked, false);
  await controller.set(true);
  assert.equal(writes, 1);
  assert.equal(state.checked, false);
  assert.match(state.message, /write failed/);
});

test('switch renders requested state immediately and reconciles after a failed write', async () => {
  const { createStartupController } = require('../ui/refresh.js');
  let state, release;
  const controller = createStartupController(
    async () => false,
    () => new Promise((_, reject) => { release = () => reject(Error('write failed')); }),
    next => { state = next; }
  );
  await controller.refresh();
  const pending = controller.set(true);
  assert.equal(state.checked, true);
  assert.equal(state.disabled, true);
  await Promise.resolve();
  release();
  await pending;
  assert.equal(state.checked, false);
  assert.equal(state.disabled, false);
});
