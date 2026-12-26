// Stands in for Google Analytics: links and forms wait for its answer on some pages.
(() => {
  const tracker = new Proxy({}, { get: (_, name) => name === "then" || typeof name === "symbol" ? undefined : () => undefined });
  const name = window.GoogleAnalyticsObject || "ga";
  const waiting = window[name]?.q ?? [];
  const ga = (...given) => {
    const last = given.at(-1);
    const answer = typeof last === "function" ? last : last?.hitCallback;
    if (typeof answer === "function") setTimeout(() => answer(tracker), 1);
  };
  Object.assign(ga, { create: () => tracker, getByName: () => tracker, getAll: () => [], remove() {}, loaded: true });
  window[name] = ga;
  for (const given of waiting) ga(...given);
})();
