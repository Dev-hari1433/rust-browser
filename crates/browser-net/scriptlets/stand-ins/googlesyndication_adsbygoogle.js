// Stands in for the script of Google's ads, for pages that look whether it is there.
(() => {
  window.adsbygoogle = { loaded: true, push() {} };
  const fill = () => {
    for (const place of document.querySelectorAll("ins.adsbygoogle:not([data-ad-status])")) {
      place.dataset.adStatus = "unfilled";
      place.dataset.adsbygoogleStatus = "done";
    }
  };
  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", fill, { once: true });
  else fill();
})();
