// Stands in for Google's script that fills the places for ads. Written for this browser.
(() => {
  const nothing = () => {};
  // Every call can be followed by another one on the same object.
  const lenient = (known) => {
    const it = new Proxy(known, { get: (target, name) => name in target ? target[name] : typeof name === "symbol" || name === "then" ? undefined : () => it });
    return it;
  };
  const slot = (path = "", _size, id = "") => lenient({
    getAdUnitPath: () => path, getSlotElementId: () => id, getTargeting: () => [], getTargetingKeys: () => [],
    getResponseInformation: () => null, getAttributeKeys: () => [], getAttribute: () => null, getCategoryExclusions: () => [],
  });
  const service = () => lenient({ getSlots: () => [], getTargeting: () => [], getTargetingKeys: () => [], getAttribute: () => null, isInitialLoadDisabled: () => false, getVersion: () => "" });
  const pubads = service();
  const waiting = window.googletag?.cmd ?? [];
  const run = (action) => { try { action(); } catch (error) { console.error(error); } };
  window.googletag = {
    ...window.googletag,
    apiReady: true, pubadsReady: true,
    cmd: { push(...actions) { actions.forEach(run); return 1; } },
    pubads: () => pubads, companionAds: service, content: service,
    defineSlot: slot, defineOutOfPageSlot: (path, id) => slot(path, null, id),
    sizeMapping: () => { const it = { addSize: () => it, build: () => null }; return it; },
    display: nothing, enableServices: nothing, disablePublisherConsole: nothing, destroySlots: () => true, setConfig: nothing, getVersion: () => "",
    setAdIframeTitle: nothing, openConsole: nothing, enums: { OutOfPageFormat: {} },
  };
  if (Array.isArray(waiting)) waiting.forEach((action) => typeof action === "function" && run(action));
})();
