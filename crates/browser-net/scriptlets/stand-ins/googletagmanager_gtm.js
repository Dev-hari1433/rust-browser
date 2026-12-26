// Stands in for Google Tag Manager: goes on with what waits for its answer.
(() => {
  const layer = (window.dataLayer ??= []);
  const answer = (entry) => {
    const action = entry?.eventCallback ?? entry?.[2]?.event_callback;
    if (typeof action === "function") setTimeout(action, 1);
  };
  [...layer].forEach(answer);
  layer.push = (...entries) => {
    entries.forEach(answer);
    return Array.prototype.push.apply(layer, entries);
  };
  document.documentElement.classList.remove("async-hide");
  window.dataLayer.hide?.end?.();
})();
