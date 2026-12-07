const APPEARANCES = ['system', 'light', 'dark'];
function normalizeAppearance(value) { return APPEARANCES.includes(value) ? value : 'system'; }
function resolveAppearance(value, systemDark) {
  const mode = normalizeAppearance(value);
  return mode === 'system' ? (systemDark ? 'dark' : 'light') : mode;
}
function createAppearanceController(storage, media, render) {
  const key = 'btd-appearance';
  let mode = 'system';
  try { mode = normalizeAppearance(storage.getItem(key)); } catch {}
  function apply() { render(mode, resolveAppearance(mode, media.matches)); }
  function set(value) {
    mode = normalizeAppearance(value);
    try { storage.setItem(key, mode); } catch {}
    apply();
  }
  media.addEventListener('change', apply);
  apply();
  return { set, get: () => mode };
}
if (typeof module !== 'undefined') module.exports = { normalizeAppearance, resolveAppearance, createAppearanceController };
