// Runs the extension's scripts without a browser: `node --test android/extension-tests/*.mjs`.
// The tests in `android/e2e` run them inside the app.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import vm from "node:vm";

const source = (name) =>
  readFileSync(new URL(`../app/src/main/assets/extension/${name}`, import.meta.url), "utf8");

// --- background.js ---

/** The extension with an app that answers through `app`. */
function background(app) {
  const listeners = {};
  const event = (name) => ({
    addListener(listener, filter, extra) { (listeners[name] ??= []).push({ listener, extra }); },
  });
  const registered = new Map();
  const sent = [];
  let changes = 0;
  let deliver;
  const tell = async (message) => {
    deliver(message);
    await new Promise((resolve) => setTimeout(resolve, 5));
  };
  const port = {
    onDisconnect: { addListener() {} },
    onMessage: { addListener(listener) { deliver = listener; } },
    disconnect() {},
    postMessage(message) {
      sent.push(message);
      if (message.type === "ready") queueMicrotask(() => deliver({ type: "welcome" }));
      if (message.id && message.type !== "answer") {
        app(message).then((value) => deliver({ type: "answer", id: message.id, value }), () => {});
      }
    },
  };
  const browser = {
    runtime: { connectNative: () => port, onMessage: event("message") },
    webRequest: Object.fromEntries(
      ["onBeforeRequest", "onHeadersReceived", "onResponseStarted", "onErrorOccurred", "onCompleted"]
        .map((name) => [name, event(name)]),
    ),
    tabs: { onRemoved: event("removed") },
    scripting: {
      async unregisterContentScripts() { changes++; registered.clear(); },
      async registerContentScripts(scripts) { scripts.forEach((script) => registered.set(script.id, script)); },
    },
    dns: { resolve: async (host) => ({ canonicalName: host === "metrics.news.example" ? "tracker.example" : host }) },
  };
  vm.runInNewContext(source("background.js"), { browser, console, setTimeout, clearTimeout, queueMicrotask, URL });
  const blocking = (name) => listeners[name].find(({ extra }) => extra?.includes("blocking")).listener;
  return {
    sent,
    registered,
    before: blocking("onBeforeRequest"),
    received: blocking("onHeadersReceived"),
    tell,
    push: (rules) => tell({ type: "rules", rules }),
    changes: () => changes,
  };
}

let lastRequest = 0;
const request = (url, more = {}) => ({
  requestId: String(++lastRequest), tabId: 1, url, method: "GET", type: "script", thirdParty: true,
  documentUrl: "https://news.example/", responseHeaders: [], ...more,
});
const later = (millis, value) => new Promise((resolve) => setTimeout(resolve, millis, value));
const plain = (value) => JSON.parse(JSON.stringify(value));
const NOTHING = { uncloak: false, scriptless: [], allScriptless: false, scripted: [], ads: [], shorts: [], promoted: [], members: [] };

test("a request does what the app says", async () => {
  const extension = background(async ({ url }) => (url.includes("ads") ? { cancel: true } : {}));
  assert.deepEqual(plain(await extension.before(request("https://ads.example/x.js"))), { cancel: true });
  assert.deepEqual(plain(await extension.before(request("https://cdn.example/x.js"))), {});
});

test("a request waits 50 ms and no longer, and a late answer still stops it", async () => {
  const extension = background(() => later(75, { cancel: true }));
  const late = request("https://ads.example/x.js");
  const start = performance.now();
  assert.deepEqual(plain(await extension.before(late)), {});
  const waited = performance.now() - start;
  assert.ok(waited >= 45 && waited < 74, `waited ${waited} ms`);
  assert.deepEqual(plain(await extension.received(late)), { cancel: true });
});

test("an answer that is very late still stops it before the page gets anything", async () => {
  const extension = background(() => later(400, { cancel: true }));
  const late = request("https://ads.example/x.js");
  assert.deepEqual(plain(await extension.before(late)), {});
  assert.deepEqual(plain(await extension.received(late)), { cancel: true });
});

test("without any answer everything loads", async () => {
  const extension = background(() => new Promise(() => {}));
  const lost = request("https://cdn.example/x.js");
  assert.deepEqual(plain(await extension.before(lost)), {});
  const start = performance.now();
  assert.deepEqual(plain(await extension.received(lost)), {});
  assert.ok(performance.now() - start < 1100);
});

test("a whole page waits for its answer, which may be to encrypt it", async () => {
  const redirectUrl = "https://news.example/";
  const extension = background(() => later(120, { redirectUrl }));
  const page = request("http://news.example/", { type: "main_frame" });
  assert.deepEqual(plain(await extension.before(page)), { redirectUrl });
});

test("scripts can be forbidden on one site, with the frames in it", async () => {
  const extension = background(async () => ({}));
  await extension.push({ ...NOTHING, scriptless: ["news.example"] });
  const policy = async (details) => {
    const { responseHeaders } = await extension.received(request(details.url, { thirdParty: false, ...details }));
    return responseHeaders?.find(({ name }) => name === "Content-Security-Policy")?.value;
  };
  assert.match(await policy({ url: "https://www.news.example/", type: "main_frame" }), /script-src 'none'/);
  const frame = { type: "sub_frame", frameAncestors: [{ url: "https://news.example/" }] };
  assert.match(await policy({ url: "https://frame.example/", ...frame }), /script-src 'none'/);
  assert.equal(await policy({ url: "https://notnews.example/", type: "main_frame" }), undefined);
  assert.equal(await policy({ url: "https://news.example/x.js" }), undefined);
});

test("scripts can be forbidden everywhere but on one site", async () => {
  const extension = background(async () => ({}));
  await extension.push({ ...NOTHING, allScriptless: true, scripted: ["news.example"] });
  const isForbidden = async (url) => {
    const { responseHeaders } = await extension.received(request(url, { type: "main_frame" }));
    return Boolean(responseHeaders);
  };
  assert.equal(await isForbidden("https://www.news.example/"), false);
  assert.equal(await isForbidden("https://other.example/"), true);
});

test("names of the page's own site are looked up only for strict blocking", async () => {
  const asked = [];
  const extension = background(async (message) => { asked.push(message.canonical); return {}; });
  const own = () => extension.before(request("https://metrics.news.example/m.js", { thirdParty: false }));
  await own();
  await extension.push({ ...NOTHING, uncloak: true });
  await own();
  await extension.before(request("https://cdn.example/m.js"));
  assert.deepEqual(asked, [null, "tracker.example", null]);
});

test("the console is listened to only with the developer tools, and nothing is registered twice", async () => {
  const extension = background(async () => ({}));
  await extension.push({ ...NOTHING, ads: ["m.youtube.com"] });
  await extension.tell({ type: "console", on: true });
  assert.deepEqual([...extension.registered.keys()], ["youtube-ads", "console"]);
  const changes = extension.changes();
  await extension.push({ ...NOTHING, ads: ["m.youtube.com"] });
  await extension.tell({ type: "console", on: true });
  assert.equal(extension.changes(), changes);
  await extension.tell({ type: "console", on: false });
  assert.deepEqual([...extension.registered.keys()], ["youtube-ads"]);
});

test("the scripts for YouTube follow the settings", async () => {
  const extension = background(async () => ({}));
  await extension.push({ ...NOTHING, ads: ["m.youtube.com"], shorts: ["m.youtube.com"] });
  assert.deepEqual([...extension.registered.keys()], ["youtube-ads", "youtube-shorts"]);
  const ads = plain(extension.registered.get("youtube-ads"));
  assert.deepEqual([ads.world, ads.runAt, ads.matches], ["MAIN", "document_start", ["*://m.youtube.com/*"]]);
  for (const { js = [], css = [] } of extension.registered.values()) [...js, ...css].forEach(source);
  await extension.push(NOTHING);
  assert.equal(extension.registered.size, 0);
});

// --- content.js ---

/** What the script tells about the icons of a page that is there already. */
async function iconOf(links) {
  const sent = [];
  const window = {};
  window.top = window;
  const elements = links.map(({ sizes, ...link }) => ({
    type: "", ...link, sizes: sizes && Object.assign(sizes.split(" "), { contains: (name) => sizes.split(" ").includes(name) }),
  }));
  const element = { id: "", classList: [], querySelectorAll: () => [] };
  vm.runInNewContext(source("content.js"), {
    window, URL, setTimeout, console,
    location: { href: "https://news.example/today" },
    MutationObserver: class { observe() {} },
    document: { readyState: "complete", documentElement: element, querySelectorAll: (what) => what === "p" ? [] : elements },
    browser: {
      runtime: {
        onMessage: { addListener() {} },
        connectNative: () => ({ onMessage: { addListener() {} }, postMessage() {} }),
        sendMessage: async (message) => { sent.push(message); },
      },
    },
  });
  await new Promise((resolve) => setTimeout(resolve, 0));
  return sent.find(({ type }) => type === "icon")?.icon;
}

test("the app hears of the icon that looks best on a tile", async () => {
  const icon = (href, rel = "icon", sizes) => ({ href, rel, sizes });
  assert.equal(await iconOf([]), "https://news.example/favicon.ico");
  assert.equal(await iconOf([icon("https://x.test/16", "icon", "16x16"), icon("https://x.test/64", "icon", "64x64")]), "https://x.test/64");
  assert.equal(await iconOf([icon("https://x.test/64", "icon", "64x64"), icon("https://x.test/a", "apple-touch-icon")]), "https://x.test/a");
  assert.equal(await iconOf([icon("https://x.test/huge", "icon", "1024x1024"), icon("https://x.test/a", "apple-touch-icon")]), "https://x.test/a");
  // Data in the page itself is no address that the app could load.
  assert.equal(await iconOf([icon("data:image/png,x")]), "https://news.example/favicon.ico");
});

/** Whether the script finds an article in a page with paragraphs of these lengths. */
async function findsArticle(lengths, pathname = "/story", closest = null) {
  const sent = [];
  const window = {};
  window.top = window;
  const paragraphs = lengths.map((length) => ({ textContent: "x".repeat(length), closest: () => closest, getClientRects: () => [{}] }));
  const element = { id: "", classList: [], querySelectorAll: () => [] };
  let hear;
  vm.runInNewContext(source("content.js"), {
    window, URL, setTimeout, console,
    location: { href: `https://news.example${pathname}`, pathname },
    MutationObserver: class { observe() {} },
    document: { readyState: "complete", documentElement: element, querySelectorAll: (what) => what === "p" ? paragraphs : [] },
    browser: {
      runtime: {
        onMessage: { addListener() {} },
        connectNative: () => ({ onMessage: { addListener(listener) { hear = listener; } }, postMessage: (message) => sent.push(message) }),
        sendMessage: async () => {},
      },
    },
  });
  hear({ type: "welcome" });
  await new Promise((resolve) => setTimeout(resolve, 0));
  return sent.some(({ type, url }) => type === "article" && url === `https://news.example${pathname}`);
}

test("the reader mode is offered for articles only", async () => {
  assert.equal(await findsArticle([500, 600, 700, 800]), true);
  assert.equal(await findsArticle([500, 600]), false);
  assert.equal(await findsArticle(Array(100).fill(60)), false, "many short texts are a list");
  assert.equal(await findsArticle([500, 600, 700, 800], "/"), false, "a first page only leads to articles");
  assert.equal(await findsArticle([500, 600, 700, 800], "/story", {}), false, "not in what surrounds the article");
});

test("skipping moves the video that fills the screen, and stays inside of it", async () => {
  let listener;
  const video = (at, duration, paused) => ({ readyState: 4, currentTime: at, duration, paused });
  const [clip, film, live] = [video(5, 30, false), video(55, 60, true), video(500, Infinity, false)];
  const element = { id: "", classList: [], querySelectorAll: () => [] };
  const document = {
    readyState: "loading", documentElement: element, addEventListener() {}, fullscreenElement: null,
    querySelectorAll: () => [clip, film],
  };
  const window = {};
  window.top = {};
  vm.runInNewContext(source("content.js"), {
    window, URL, setTimeout, console, document, location: { href: "https://news.example/" }, MutationObserver: class { observe() {} },
    browser: { runtime: { onMessage: { addListener(added) { listener = added; } }, sendMessage: async () => {} } },
  });
  const skip = (seconds) => listener({ type: "skip", seconds });
  skip(10);
  assert.deepEqual([clip.currentTime, film.currentTime], [15, 55]);
  document.fullscreenElement = { contains: (it) => it === film };
  skip(10);
  assert.equal(film.currentTime, 60);
  skip(-10);
  assert.equal(film.currentTime, 50);
  document.fullscreenElement = null;
  document.querySelectorAll = () => [live];
  skip(-600);
  assert.equal(live.currentTime, 0);
  document.querySelectorAll = () => [];
  skip(10);
});

// --- youtube/ads.js ---

function youtube() {
  class Response { async json() { return JSON.parse(this.body); } }
  class MutationObserver { observe() {} }
  const context = vm.createContext({ Response, MutationObserver, document: { addEventListener() {} } });
  vm.runInContext("var window = globalThis;", context);
  vm.runInContext(source("youtube/ads.js"), context);
  return (code) => vm.runInContext(code, context);
}

const VIDEO = '{"adPlacements":[1],"playerAds":[1],"adSlots":[1],"adBreakHeartbeatParams":"x","videoDetails":{"title":"T"}}';
const WITHOUT_ADS = '{"videoDetails":{"title":"T"}}';

test("ads are cut out of every way in which a video is described", async () => {
  const run = youtube();
  assert.equal(run(`JSON.stringify(JSON.parse('${VIDEO}'))`), WITHOUT_ADS);
  assert.equal(run(`JSON.stringify(JSON.parse('{"playerResponse":${VIDEO}}').playerResponse)`), WITHOUT_ADS);
  assert.equal(run(`JSON.stringify(JSON.parse('[{"playerResponse":${VIDEO}},{"a":1}]')[0].playerResponse)`), WITHOUT_ADS);
  assert.equal(run(`window.ytInitialPlayerResponse = ${VIDEO}; JSON.stringify(ytInitialPlayerResponse)`), WITHOUT_ADS);
  const fetched = await run(`Object.assign(new Response(), { body: '{"playerResponse":${VIDEO}}' }).json()`);
  assert.equal(JSON.stringify(fetched.playerResponse), WITHOUT_ADS);
});

test("everything else stays as it is", () => {
  const run = youtube();
  for (const text of ['{"adSlot":1,"items":[{"a":null}]}', "[1,2]", "null", '"adSlots"', "3"]) {
    assert.equal(run(`JSON.stringify(JSON.parse('${text}'))`), text);
  }
  assert.throws(() => run("JSON.parse('{')"), { name: "SyntaxError" });
  assert.match(run("JSON.parse.toString()"), /native code/);
  assert.equal(run(`JSON.parse('{"a":2}', (key, value) => key === "a" ? value + 1 : value).a`), 3);
});

test("ads between Shorts are left out", () => {
  const run = youtube();
  const entries = '{"entries":[{"command":{"reelWatchEndpoint":{"adClientParams":{"isAd":true}}}},{"command":{"reelWatchEndpoint":{"videoId":"v"}}}]}';
  assert.equal(run(`JSON.parse('${entries}').entries.map((it) => it.command.reelWatchEndpoint.videoId).join()`), "v");
  assert.equal(run(`JSON.parse('{"reelWatchSequenceResponse":${entries}}').reelWatchSequenceResponse.entries.length`), 1);
});
