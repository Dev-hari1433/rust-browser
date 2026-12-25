"use strict";

// GeckoView does not tell the app the HTTP status of a page, nor its own name for a
// network error. Both belong in an error report. Nothing here blocks or changes a
// request, so pages load the same if this fails.

const pages = { urls: ["<all_urls>"], types: ["main_frame"] };

let unsent = null;

// A phone can load its first page before the app listens to this. Such a message fails or
// is never answered, so it is sent again until the app confirms it.
function send(message, triesLeft) {
  if (unsent !== message || triesLeft === 0) return;
  browser.runtime.sendNativeMessage("browser", message).then((answer) => {
    if (answer === "received" && unsent === message) unsent = null;
  }, () => {});
  setTimeout(send, 500, message, triesLeft - 1);
}

function tell(message) {
  unsent = message;
  send(message, 40);
}

function answered(details) {
  // The answer to a redirect is not the answer to the page.
  if (details.statusCode < 300 || details.statusCode >= 400) {
    tell({ status: details.statusCode, server: details.ip || null });
  }
}

let sawRequest = false;
browser.webRequest.onBeforeRequest.addListener(() => {
  sawRequest = true;
  // What was not sent by now is about the page before.
  unsent = null;
}, pages);
browser.webRequest.onHeadersReceived.addListener(answered, pages);
// Also called for pages from the cache.
browser.webRequest.onResponseStarted.addListener(answered, pages);
browser.webRequest.onErrorOccurred.addListener((details) => {
  if (details.error !== "NS_BINDING_ABORTED") {
    tell({ error: details.error, server: details.ip || null });
  }
}, pages);

// The first page may even have been answered before this script ran. The page knows.
async function catchUp(triesLeft) {
  if (sawRequest || unsent || triesLeft === 0) return;
  setTimeout(() => catchUp(triesLeft - 1).catch(() => {}), 1000);
  for (const tab of await browser.tabs.query({})) {
    const [status] = await browser.tabs.executeScript(tab.id, {
      code: 'performance.getEntriesByType("navigation")[0]?.responseStatus',
      runAt: "document_start",
    });
    if (status > 0 && !sawRequest) tell({ status, server: null });
  }
}
catchUp(10).catch(() => {});
