const el = document.getElementById('toast');
let timer;

/** Show an error message at the bottom of the window for a few seconds. */
export function toast(message) {
  el.textContent = String(message);
  el.classList.add('show');
  clearTimeout(timer);
  timer = setTimeout(() => el.classList.remove('show'), 5000);
}
