// Preserve the user's chosen window height unless the panel actually needs more space.
function createSettingsSizer(resize) {
  let baseline = null;
  let fitted = null;
  return async function fit(open, currentHeight, contentHeight) {
    if (open) {
      baseline = currentHeight;
      const target = Math.max(currentHeight, Math.ceil(contentHeight) + 2);
      fitted = target > currentHeight ? await resize(target) : null;
    } else {
      const shouldRestore = fitted !== null && Math.abs(currentHeight - fitted) <= 3;
      const target = baseline;
      baseline = null;
      fitted = null;
      if (shouldRestore && target !== null && target < currentHeight) {
        await resize(Math.max(target, Math.ceil(contentHeight) + 2));
      }
    }
  };
}
if (typeof module !== 'undefined') module.exports = { createSettingsSizer };
