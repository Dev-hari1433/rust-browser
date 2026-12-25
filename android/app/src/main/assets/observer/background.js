"use strict";

// GeckoView does not tell the app the HTTP status of a page, nor its own name for a
// network error. Both belong in an error report. Nothing here blocks or changes a
// request, so pages load the same if this fails.

const pages = { urls: ["<all_urls>"], types: ["main_frame"] };

function tell(message) {
  browser.runtime.sendNativeMessage("browser", message).catch(() => {});
}

function answered(details) {
  // The answer to a redirect is not the answer to the page.
  if (details.statusCode < 300 || details.statusCode >= 400) {
    tell({ status: details.statusCode, server: details.ip || null });
  }
}

browser.webRequest.onHeadersReceived.addListener(answered, pages);
// Also called for pages from the cache.
browser.webRequest.onResponseStarted.addListener(answered, pages);

browser.webRequest.onErrorOccurred.addListener((details) => {
  if (details.error !== "NS_BINDING_ABORTED") {
    tell({ error: details.error, server: details.ip || null });
  }
}, pages);
