"use strict";

// GeckoView leaves requests, cookies and changes to pages to extensions. This one decides
// nothing itself: it asks the app, where Rust has the rules, and carries out the answers.

// How long a request waits for the app. Then it goes on as if there were no rules, because
// a slow page is worse than an ad. An answer that comes later still stops the request, as
// long as the server has not sent anything that the page could have used.
const PATIENCE = 50;
// Once the server has answered, an answer of the app that is still missing is worth more: by
// then only a busy phone is the reason, and what was counted as blocked must not load.
const LATE_PATIENCE = 1000;
// The same for whole pages, whose answer also says whether to load them encrypted.
const PAGE_PATIENCE = 2000;
// An answer that takes longer than this is not coming. So many requests in a row without
// one mean that something is broken.
const LOST = 2000;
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
function ask(message, patience = LOST) {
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
    case "skip":
      // Also to the frames, where most videos are.
      await browser.tabs.sendMessage(message.tab, { type: "skip", seconds: message.seconds }).catch(() => {});
      break;
    case "console":
      consoleOn = message.on;
      await changeScripts();
      break;
    case "rules":
      rules = message.rules;
      await changeScripts();
      break;
    case "forget":
      icons.clear();
      break;
    case "cookies":
      tell({ type: "answer", id: message.id, value: await cookies(message).catch(() => null) });
      break;
  }
}

// --- Requests ---

/** What the app said about single sites, see PageRules in Rust. */
let rules = { uncloak: false, scriptless: [], allScriptless: false, scripted: [], ads: [], shorts: [], promoted: [], members: [] };

let unanswered = 0;

/** Requests that went on without an answer. */
const undecided = new Map();

/**
 * What YouTube cannot work without. Rust lets all of it through, see `is_essential` in
 * blocker.rs, so asking would only keep every piece of a video waiting.
 */
function isEssential(url) {
  if (!url.startsWith("https://") || !URL.canParse(url)) return false;
  const { hostname, pathname } = new URL(url);
  const isOf = (domain) => hostname === domain || hostname.endsWith(`.${domain}`);
  if (isOf("ytimg.com")) return true;
  if (isOf("googlevideo.com")) return /^\/(videoplayback|initplayback)/.test(pathname);
  if (!isOf("youtube.com")) return false;
  if (pathname.startsWith("/youtubei/v1/")) return !/^\/youtubei\/v1\/(log_event|log_interaction|att\/log)$/.test(pathname);
  return pathname.startsWith("/s/") || pathname === "/iframe_api";
}

const hostOf = (url) => URL.canParse(url) ? new URL(url).hostname : "";
const topOf = (details) => details.frameAncestors?.at(-1)?.url || details.documentUrl || null;

async function judge(details, page) {
  const verdict = await ask({
    type: "judge",
    tab: details.tabId,
    url: details.url,
    method: details.method,
    kind: details.type,
    initiator: details.documentUrl || details.originUrl || null,
    page,
    private: Boolean(details.incognito),
    canonical: await realName(details, page),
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
}

/** Waits for an answer, but not longer than allowed. Null if there is none yet. */
function within(answer, patience) {
  let timer;
  const over = new Promise((resolve) => { timer = setTimeout(resolve, patience, null); });
  return Promise.race([answer, over]).finally(() => clearTimeout(timer));
}

browser.webRequest.onBeforeRequest.addListener((details) => {
  if (unanswered >= TOO_MANY) return {};
  if (details.type !== "main_frame" && isEssential(details.url)) return {};
  return decide(details);
}, { urls: WEB }, ["blocking"]);

async function decide(details) {
  const isPage = details.type === "main_frame" || details.type === "sub_frame";
  const prepared = isPage ? prepareScripts(details.url) : null;
  const answer = judge(details, topOf(details));
  const isWhole = details.type === "main_frame";
  // They have to be there before the page is. If they take too long, they are for the next visit.
  const ready = prepared && within(prepared, isWhole ? PAGE_PATIENCE : SCRIPT_PATIENCE);
  const verdict = await within(answer, isWhole ? PAGE_PATIENCE : PATIENCE);
  if (ready && !verdict?.cancel) await ready;
  if (verdict === null) {
    undecided.set(details.requestId, answer);
    catchLate();
  }
  return verdict ?? {};
}

// --- Scripts of the filter lists ---

// How long a frame waits for them. They come from memory, so this is only for a busy phone. The
// page itself waits longer, because the first one is asked for while the browser still starts.
const SCRIPT_PATIENCE = 300;
const MANY_SITES = 50;

/** What runs in the pages of each host, before the pages' own scripts. */
const siteScripts = new Map();

async function prepareScripts(url) {
  const host = hostOf(url);
  const code = host && await ask({ type: "scripts", url });
  if (typeof code !== "string") return;
  const known = siteScripts.get(host);
  if ((known?.code ?? "") === code) return known?.registered;
  dropScripts(host);
  if (!code) return;
  if (siteScripts.size >= MANY_SITES) dropScripts(siteScripts.keys().next().value);
  const registered = browser.contentScripts.register({
    matches: [`*://${host}/*`],
    js: [{ code }],
    allFrames: true,
    matchAboutBlank: true,
    runAt: "document_start",
    world: "MAIN",
  }).catch((error) => {
    console.error(String(error));
    return null;
  });
  siteScripts.set(host, { code, registered });
  await registered;
}

function dropScripts(host) {
  siteScripts.get(host)?.registered.then((it) => it?.unregister());
  siteScripts.delete(host);
}

// Listening to every answer of every server costs each of them a trip to this script and back.
// So that only happens while requests have gone on without a verdict, and a while longer,
// because a busy phone stays busy.
const BUSY = 30000;
let calm = null;

function catchLate() {
  if (calm === null) {
    browser.webRequest.onHeadersReceived.addListener(stopLate, { urls: WEB }, ["blocking"]);
    browser.webRequest.onCompleted.addListener(forget, { urls: WEB });
    browser.webRequest.onErrorOccurred.addListener(forget, { urls: WEB });
  }
  clearTimeout(calm);
  calm = setTimeout(() => {
    // A server may still owe an answer.
    if (undecided.size) return catchLate();
    calm = null;
    browser.webRequest.onHeadersReceived.removeListener(stopLate);
    browser.webRequest.onCompleted.removeListener(forget);
    browser.webRequest.onErrorOccurred.removeListener(forget);
  }, BUSY);
}

function forget({ requestId }) {
  undecided.delete(requestId);
}

async function stopLate({ requestId }) {
  const late = undecided.get(requestId);
  if (!late) return {};
  undecided.delete(requestId);
  const verdict = await within(late, LATE_PATIENCE);
  return verdict?.cancel || verdict?.redirectUrl ? verdict : {};
}

browser.webRequest.onHeadersReceived.addListener((details) => {
  const isFrame = details.type === "sub_frame";
  // A whole page belongs to its own site, a frame to that of the page around it.
  if (!isScriptless(hostOf((isFrame && topOf(details)) || details.url))) return {};
  const header = { name: "Content-Security-Policy", value: "script-src 'none'; worker-src 'none'" };
  return { responseHeaders: [...details.responseHeaders, header] };
}, { urls: ["http://*/*", "https://*/*"], types: ["main_frame", "sub_frame"] }, ["blocking", "responseHeaders"]);

const isScriptless = (host) => rules.allScriptless ? !isOn(rules.scripted, host) : isOn(rules.scriptless, host);
const isOn = (sites, host) => sites.some((site) => host === site || host.endsWith(`.${site}`));

// --- Trackers behind a name of the page's own site ---

const names = new Map();

/** The host that a name of the page's own site stands for (CNAME), if it is another one. */
async function realName({ url, type, thirdParty }, page) {
  const host = hostOf(url);
  if (!rules.uncloak || thirdParty || type === "main_frame" || !page || host === hostOf(page)) return null;
  if (!names.has(host)) {
    if (names.size >= 500) names.delete(names.keys().next().value);
    const found = browser.dns.resolve(host, ["canonical_name"]).then((it) => it.canonicalName, () => null);
    names.set(host, found);
  }
  const name = await names.get(host);
  return name && name !== host ? name : null;
}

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

// A video that covers the page, see content.js. What is around it must neither cut it off nor
// be the frame that it is placed in.
const FILLING = `
  [data-fills-window] {
    position: fixed !important; inset: 0 !important; width: 100vw !important; height: 100vh !important;
    min-width: 0 !important; min-height: 0 !important; max-width: none !important; max-height: none !important;
    margin: 0 !important; padding: 0 !important; border: 0 !important; border-radius: 0 !important;
    transform: none !important; translate: none !important; scale: none !important; object-fit: contain !important;
    background: #000 !important; opacity: 1 !important; visibility: visible !important; z-index: 2147483647 !important;
  }
  [data-around-video] {
    transform: none !important; translate: none !important; scale: none !important; rotate: none !important;
    filter: none !important; backdrop-filter: none !important; perspective: none !important; will-change: auto !important;
    contain: none !important; container-type: normal !important; content-visibility: visible !important;
    clip-path: none !important; mask: none !important; overflow: hidden !important; opacity: 1 !important;
    z-index: 2147483647 !important;
  }`;

const style = (code, frameId) => ({ code, frameId, cssOrigin: "user", runAt: "document_start" });

browser.runtime.onMessage.addListener(async (message, sender) => {
  const tab = sender.tab?.id;
  const frameId = sender.frameId;
  if (tab === undefined) return null;
  if (message.type === "hello") {
    addTo(tab, frameId, sender.url).catch(() => {});
    return { tab, scriptless: isScriptless(hostOf((frameId !== 0 && sender.tab.url) || sender.url)) };
  }
  if (message.type === "tap") tell({ type: "tap", tab, link: message.link, control: message.control });
  if (message.type === "names") {
    const css = await ask({ type: "hiding", url: sender.url, classes: message.classes, ids: message.ids });
    // The page may be gone by now.
    if (css) await browser.tabs.insertCSS(tab, style(css, frameId)).catch(() => {});
  }
  if (message.type === "fill") await browser.tabs.insertCSS(tab, style(FILLING, frameId)).catch(() => {});
  // Nothing may stay of a private page, so it keeps its letter.
  if (message.type === "icon" && !sender.tab.incognito) await sendIcon(hostOf(sender.url), message.icon).catch(() => {});
  return null;
});

/** The icon that the app has for each host, by its address. */
const icons = new Map();

async function sendIcon(host, url) {
  if (icons.get(host) === url) return;
  icons.set(host, url);
  // Without cookies, and without a second copy in the engine's cache.
  const response = await fetch(url, { credentials: "omit", cache: "no-store", referrerPolicy: "no-referrer" });
  if (!response.ok) return;
  const file = await response.blob();
  if (!file.size || file.size > 500_000) return;
  tell({ type: "icon", host, picture: await draw(file) });
}

/** Whatever format it has, as a PNG that Android can read. */
async function draw(file) {
  const image = new Image();
  image.src = URL.createObjectURL(file);
  try {
    await image.decode();
    const canvas = document.createElement("canvas");
    // A picture without a size of its own fills it.
    const size = Math.min(Math.max(image.naturalWidth, image.naturalHeight) || 144, 144);
    canvas.width = canvas.height = size;
    const scale = Math.min(size / (image.naturalWidth || size), size / (image.naturalHeight || size));
    const [width, height] = [(image.naturalWidth || size) * scale, (image.naturalHeight || size) * scale];
    canvas.getContext("2d").drawImage(image, (size - width) / 2, (size - height) / 2, width, height);
    return canvas.toDataURL("image/png").split(",")[1];
  } finally {
    URL.revokeObjectURL(image.src);
  }
}

async function addTo(tab, frameId, url) {
  const additions = await ask({ type: "additions", tab, url }, 10000);
  if (additions === null) return;
  const { styles, scripts, procedures } = additions;
  const work = styles.map((code) => browser.tabs.insertCSS(tab, style(code, frameId)));
  if (procedures?.length) work.push(browser.tabs.sendMessage(tab, { type: "procedures", procedures }, { frameId }));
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

// --- YouTube ---

// See the files for what they do. They are only there while they are wanted, because a
// script in a page has no other way to learn about the settings before the page starts.
const YOUTUBE = {
  ads: { js: ["youtube/ads.js"], css: ["youtube/ads.css"] },
  shorts: { css: ["youtube/shorts.css"] },
  promoted: { css: ["youtube/promoted.css"] },
  members: { css: ["youtube/members.css"] },
};

// So is the script that listens to the console of pages.
const CONSOLE = {
  id: "console",
  matches: ["http://*/*", "https://*/*"],
  js: ["console.js"],
  runAt: "document_start",
  persistAcrossSessions: false,
};

let consoleOn = false;
let registered = "[]";
let changing = Promise.resolve();

function changeScripts() {
  // One after the other, or two changes in a row would mix.
  changing = changing.then(async () => {
    const scripts = Object.entries(YOUTUBE)
      .filter(([name]) => rules[name].length)
      .map(([name, files]) => ({
        id: `youtube-${name}`,
        matches: rules[name].map((host) => `*://${host}/*`),
        ...files,
        allFrames: true,
        runAt: "document_start",
        world: "MAIN",
        cssOrigin: "user",
        persistAcrossSessions: false,
      }));
    if (consoleOn) scripts.push(CONSOLE);
    // A page that starts in between would go without them, so only if there is a change.
    const wanted = JSON.stringify(scripts);
    if (wanted === registered) return;
    registered = null;
    await browser.scripting.unregisterContentScripts();
    if (scripts.length) await browser.scripting.registerContentScripts(scripts);
    registered = wanted;
  }).catch((error) => console.error(String(error)));
  return changing;
}

connect();
