const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const read = name => fs.readFileSync(path.join(__dirname, '..', name), 'utf8');
const config = JSON.parse(read('src-tauri/tauri.conf.json'));
const capabilities = JSON.parse(read('src-tauri/capabilities/default.json'));
test('production CSP restricts scripts, styles and remote connections', () => {
  const directives = Object.fromEntries(config.app.security.csp.split(';').map(x => { const [key, ...values] = x.trim().split(/\s+/); return [key, values]; }));
  assert.deepEqual(directives['script-src'], ["'self'"]);
  assert.deepEqual(directives['style-src'], ["'self'"]);
  assert.deepEqual(directives['connect-src'], ["'self'", 'ipc:', 'http://ipc.localhost']);
  assert.deepEqual(directives['object-src'], ["'none'"]);
  assert.deepEqual(directives['frame-src'], ["'none'"]);
});
test('development CSP allows local reload but not arbitrary remote connections', () => {
  assert.match(config.app.security.devCsp, /ws:\/\/localhost:\*/);
  assert.match(config.app.security.devCsp, /ws:\/\/127\.0\.0\.1:\*/);
  assert.doesNotMatch(config.app.security.devCsp, /unsafe-inline|unsafe-eval/);
});
test('HTML only loads local external scripts and styles', () => {
  const html = read('ui/index.html');
  assert.doesNotMatch(html, /<style\b|<script\s*>|\son\w+=/i);
  for (const match of html.matchAll(/<(?:script|link)\b[^>]*\b(?:src|href)="([^"]+)"/gi)) {
    assert.match(match[1], /^[\w.-]+$/);
    assert.ok(fs.existsSync(path.join(__dirname, '..', 'ui', match[1])));
  }
});
test('frontend capabilities are limited to events and startup settings', () => {
  assert.deepEqual(capabilities.windows, ['main']);
  assert.deepEqual([...capabilities.permissions].sort(), ['core:event:allow-listen','core:event:allow-unlisten','autostart:allow-enable','autostart:allow-disable','autostart:allow-is-enabled'].sort());
});
