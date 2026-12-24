// Whether pulling down at this point would find nothing left to scroll up to. Pages that
// handle such gestures themselves, like maps, say so with `touch-action`.
(x, y) => {
  if (scrollY > 0) return false;
  let element = document.elementFromPoint(x / devicePixelRatio, y / devicePixelRatio);
  for (; element && element !== document.documentElement; element = element.parentElement) {
    if (element.scrollTop > 0 || element.tagName === 'CANVAS') return false;
    const action = getComputedStyle(element).touchAction;
    if (action && action !== 'auto' && action !== 'manipulation' && !action.includes('pan-y')) return false;
  }
  return true;
}
