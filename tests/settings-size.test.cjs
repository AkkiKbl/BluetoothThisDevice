const test = require('node:test');
const assert = require('node:assert/strict');
const { createSettingsSizer } = require('../ui/settings-size.js');
test('settings expands only enough for content and restores the prior height', async () => {
  const calls = [];
  const fit = createSettingsSizer(async h => { calls.push(h); return h; });
  await fit(true, 330, 351.8);
  await fit(false, 354, 284.8);
  assert.deepEqual(calls, [354, 330]);
});
test('a larger manually sized window is not shrunk', async () => {
  const calls = [];
  const fit = createSettingsSizer(async h => { calls.push(h); return h; });
  await fit(true, 440, 352);
  await fit(false, 440, 285);
  assert.deepEqual(calls, []);
  await fit(true, 330, 352);
  await fit(false, 450, 285);
  assert.deepEqual(calls, [354]);
});
test('closing preserves any content that still needs more room', async () => {
  const calls = [];
  const fit = createSettingsSizer(async h => { calls.push(h); return h; });
  await fit(true, 330, 400);
  await fit(false, 402, 370);
  assert.deepEqual(calls, [402, 372]);
});
