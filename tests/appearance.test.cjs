const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { normalizeAppearance, resolveAppearance, createAppearanceController } = require('../ui/appearance.js');
test('appearance defaults to system and rejects invalid preferences', () => {
  assert.equal(normalizeAppearance(null), 'system');
  assert.equal(normalizeAppearance('bogus'), 'system');
  assert.equal(resolveAppearance('system', true), 'dark');
  assert.equal(resolveAppearance('system', false), 'light');
  assert.equal(resolveAppearance('light', true), 'light');
  assert.equal(resolveAppearance('dark', false), 'dark');
});
test('appearance persists, follows system changes only in system mode and restores', () => {
  const values = new Map();
  const storage = { getItem: key => values.get(key), setItem: (key, value) => values.set(key, value) };
  let change, rendered;
  const media = { matches: true, addEventListener: (_, callback) => { change = callback; } };
  const controller = createAppearanceController(storage, media, (...args) => { rendered = args; });
  assert.deepEqual(rendered, ['system', 'dark']);
  controller.set('light');
  media.matches = false;
  change();
  assert.deepEqual(rendered, ['light', 'light']);
  const second = createAppearanceController(storage, media, (...args) => { rendered = args; });
  assert.equal(second.get(), 'light');
  second.set('system');
  media.matches = true;
  change();
  assert.deepEqual(rendered, ['system', 'dark']);
});
test('unavailable storage does not break appearance', () => {
  let rendered;
  const controller = createAppearanceController(undefined, { matches: false, addEventListener() {} }, (...args) => { rendered = args; });
  assert.deepEqual(rendered, ['system', 'light']);
  controller.set('dark');
  assert.deepEqual(rendered, ['dark', 'dark']);
});
test('one appearance control and the original bundled app icon', () => {
  const root = path.join(__dirname, '..');
  const html = fs.readFileSync(path.join(root, 'ui/index.html'), 'utf8');
  const settings = html.match(/<div id="settings-panel"[\s\S]*?<\/label>/)[0];
  assert.doesNotMatch(settings, /appearance/i);
  assert.equal((html.match(/id="appearance-toggle"/g) || []).length, 1);
  assert.deepEqual(fs.readFileSync(path.join(root, 'ui/app-icon.png')), fs.readFileSync(path.join(root, 'src-tauri/icons/128x128.png')));
});
