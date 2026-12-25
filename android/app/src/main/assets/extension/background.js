"use strict";

// GeckoView leaves requests, cookies and changes to pages to extensions. This one decides
// nothing itself: it asks the app, where Rust has the rules, and carries out the answers.

// How long a request waits for the app. Then it goes on as if there were no rules,
// because a page without ad blocking is better than none.
const PATIENCE = 2000;
// So many requests in a row without an answer mean that something is broken.
const TOO_MANY = 5;

const WEB = ["http://*/*", "https://*/*", "ws://*/*", "wss://*/*"];
const PAGES = { urls: ["http://*/*", "https://*/*"], types: ["main_frame"] };

// --- The connection to the app ---

let port = null;
let welcome = false;
let unsent = [];
let lastId = 0;
const waiting = new Map();

function connect() {
  const attempt = browser.runtime.connectNative("browser");
  let over = false;
  const again = () => {
    if (over) return;
    over = true;
    if (port === attempt) {
      port = null;
      welcome = false;
    }
    setTimeout(connect, 200);
  };
  port = attempt;
  attempt.onDisconnect.addListener(again);
  attempt.onMessage.addListener((message) => {
    if (message.type === "welcome") {
      welcome = true;
      const messages = unsent;
      unsent = [];
      messages.forEach((unsentMessage) => attempt.postMessage(unsentMessage));
    }
    receive(message).catch((error) => console.error(String(error)));
  });
  attempt.postMessage({ type: "ready" });
  // The app may not have been listening yet.
  setTimeout(() => {
    if (!welcome && !over) {
      attempt.disconnect();
      again();
    }
  }, 1000);
}

function tell(message) {
  if (welcome) port.postMessage(message);
  else if (unsent.length < 1000) unsent.push(message);
}

/** The app's answer, or null if there is none in time. */
function ask(message, patience = PATIENCE) {
  const id = ++lastId;
  return new Promise((resolve) => {
    const timer = setTimeout(() => {
      waiting.delete(id);
      resolve(null);
    }, patience);
    waiting.set(id, (value) => {
      clearTimeout(timer);
      resolve(value);
    });
    tell({ ...message, id });
  });
}

async function receive(message) {
  switch (message.type) {
    case "answer":
      waiting.get(message.id)?.(message.value);
      waiting.delete(message.id);
      break;
    case "zoom":
      await zoom(message.tab, message.zoom);
      break;
    case "console":
      await watchConsole(message.on);
      break;
    case "cookies":
      tell({ type: "answer", id: message.id, value: await cookies(message).catch(() => null) });
      break;
  }
}

// --- Requests ---

let unanswered = 0;

browser.webRequest.onBeforeRequest.addListener(async (details) => {
  if (unanswered >= TOO_MANY) return {};
  const verdict = await ask({
    type: "judge",
    tab: details.tabId,
    url: details.url,
    method: details.method,
    kind: details.type,
    initiator: details.documentUrl || details.originUrl || null,
    page: details.frameAncestors?.at(-1)?.url || details.documentUrl || null,
    private: Boolean(details.incognito),
  });
  if (verdict !== null) {
    unanswered = 0;
    return verdict;
  }
  if (++unanswered === TOO_MANY) {
    tell({ type: "fault" });
    // It may only have been a slow moment.
    setTimeout(() => { unanswered = 0; }, 30000);
  }
  return {};
}, { urls: WEB }, ["blocking"]);

// GeckoView does not tell the app the HTTP status of a page, nor its own name for a
// network error. Both belong in an error report.
function answered(details) {
  // The answer to a redirect is not the answer to the page.
  if (details.statusCode < 300 || details.statusCode >= 400) {
    tell({ type: "answered", tab: details.tabId, url: details.url, status: details.statusCode, server: details.ip || null });
  }
}
browser.webRequest.onHeadersReceived.addListener(answered, PAGES);
// Also called for pages from the cache.
browser.webRequest.onResponseStarted.addListener(answered, PAGES);
browser.webRequest.onErrorOccurred.addListener((details) => {
  if (details.error !== "NS_BINDING_ABORTED") {
    tell({ type: "failed", tab: details.tabId, url: details.url, error: details.error });
  }
}, PAGES);

async function cookies({ url, private: isPrivate }) {
  const found = await browser.cookies.getAll({
    url,
    storeId: isPrivate ? "firefox-private" : "firefox-default",
    firstPartyDomain: null,
  });
  return found.map(({ name, value }) => (name ? `${name}=${value}` : value)).join("; ");
}

// --- Pages ---

const style = (code, frameId) => ({ code, frameId, cssOrigin: "user", runAt: "document_start" });

browser.runtime.onMessage.addListener(async (message, sender) => {
  const tab = sender.tab?.id;
  const frameId = sender.frameId;
  if (tab === undefined) return null;
  if (message.type === "hello") {
    addTo(tab, frameId, sender.url).catch(() => {});
    return { tab };
  }
  if (message.type === "names") {
    const css = await ask({ type: "hiding", url: sender.url, classes: message.classes, ids: message.ids });
    // The page may be gone by now.
    if (css) await browser.tabs.insertCSS(tab, style(css, frameId)).catch(() => {});
  }
  return null;
});

async function addTo(tab, frameId, url) {
  const additions = await ask({ type: "additions", tab, url }, 10000);
  if (additions === null) return;
  const { styles, scripts } = additions;
  const work = styles.map((code) => browser.tabs.insertCSS(tab, style(code, frameId)));
  if (frameId === 0) {
    zooms.delete(tab);
    work.push(zoom(tab, additions.zoom));
    work.push(...scripts.map((code) => browser.tabs.executeScript(tab, { code, frameId, runAt: "document_start" })));
  }
  await Promise.all(work);
}

/** The style that enlarges the page in each tab. */
const zooms = new Map();

async function zoom(tab, factor) {
  const before = zooms.get(tab);
  const now = factor === 1 ? undefined : `:root { zoom: ${factor} !important; }`;
  if (before === now) return;
  zooms.set(tab, now);
  if (now) await browser.tabs.insertCSS(tab, style(now, 0));
  if (before) await browser.tabs.removeCSS(tab, { code: before, frameId: 0, cssOrigin: "user" });
}

browser.tabs.onRemoved.addListener((tab) => zooms.delete(tab));

let consoleScript = null;

async function watchConsole(on) {
  if (on && !consoleScript) {
    consoleScript = browser.contentScripts.register({
      matches: ["http://*/*", "https://*/*"],
      js: [{ file: "console.js" }],
      runAt: "document_start",
    });
  } else if (!on && consoleScript) {
    const registered = await consoleScript;
    consoleScript = null;
    await registered.unregister();
  }
}

connect();
