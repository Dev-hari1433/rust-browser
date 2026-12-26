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
    addListener(listener, filter, extra) { (listeners[name] ??= []).push({ listener, filter, extra }); },
    removeListener(listener) { listeners[name] = listeners[name].filter((it) => it.listener !== listener); },
  });
  const registered = new Map();
  const sent = [];
  /** Scripts that run before those of a page. */
  const early = [];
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
    contentScripts: {
      async register(script) {
        early.push(script);
        return { unregister() { early.splice(early.indexOf(script), 1); } };
      },
    },
    scripting: {
      async unregisterContentScripts() { changes++; registered.clear(); },
      async registerContentScripts(scripts) { scripts.forEach((script) => registered.set(script.id, script)); },
    },
    dns: { resolve: async (host) => ({ canonicalName: host === "metrics.news.example" ? "tracker.example" : host }) },
  };
  // Those for a quiet time later must not keep the tests waiting.
  const timer = (action, millis, ...more) => {
    const started = setTimeout(action, millis, ...more);
    if (millis >= 30000) started.unref();
    return started;
  };
  vm.runInNewContext(source("background.js"), { browser, console, setTimeout: timer, clearTimeout, queueMicrotask, URL });
  /** What the engine does with the listeners that may change a request. The first change counts. */
  const blocking = (name) => async (details) => {
    for (const { listener, filter, extra } of [...listeners[name]]) {
      if (!extra?.includes("blocking") || (filter.types && !filter.types.includes(details.type))) continue;
      const change = await listener(details);
      if (Object.keys(change).length) return change;
    }
    return {};
  };
  return {
    sent,
    early,
    registered,
    before: blocking("onBeforeRequest"),
    received: blocking("onHeadersReceived"),
    tell,
    push: (rules) => tell({ type: "rules", rules }),
    changes: () => changes,
    listening: (name, type) =>
      listeners[name].filter(({ filter, extra }) => extra?.includes("blocking") && (!filter.types || filter.types.includes(type))).length,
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

test("answers of servers are only listened to after a request went on without a verdict", async () => {
  const extension = background(({ url }) => later(url.includes("ads") ? 75 : 0, {}));
  await extension.before(request("https://cdn.example/x.js"));
  assert.equal(extension.listening("onHeadersReceived", "script"), 0);
  assert.equal(extension.listening("onHeadersReceived", "main_frame"), 1);
  await extension.before(request("https://ads.example/x.js"));
  await extension.before(request("https://ads.example/y.js"));
  assert.equal(extension.listening("onHeadersReceived", "script"), 1);
});

test("what YouTube cannot work without never waits, and nothing else gets through with it", async () => {
  const extension = background(async () => ({ cancel: true }));
  const isBlocked = async (url, more) => {
    const before = extension.sent.length;
    const { cancel = false } = await extension.before(request(url, more));
    assert.equal(extension.sent.length > before, cancel, `${url}: asked`);
    return cancel;
  };
  for (const url of [
    "https://rr1---sn-4g5e.googlevideo.com/videoplayback?expire=1", "https://i.ytimg.com/vi/x/hq.jpg",
    "https://m.youtube.com/youtubei/v1/player?key=1", "https://www.youtube.com/youtubei/v1/get_watch", "https://www.youtube.com/s/player/base.js",
  ]) assert.equal(await isBlocked(url), false, url);
  for (const url of [
    "https://m.youtube.com/youtubei/v1/log_event?x=1", "https://www.youtube.com/pagead/id", "https://redirector.googlevideo.com/ad",
    "https://ytimg.com.evil.example/x", "https://evilytimg.com/x", "https://evil.example/?https://i.ytimg.com/", "http://i.ytimg.com/x.jpg",
  ]) assert.equal(await isBlocked(url), true, url);
  assert.equal(await isBlocked("https://www.youtube.com/s/x", { type: "main_frame" }), true, "whole pages are always judged");
});

test("what the lists want to run in a page is there before the page", async () => {
  let code = "first()";
  const extension = background(async ({ type, url }) => type === "scripts" ? (url.includes("news") ? code : "") : {});
  const visit = (url, type = "main_frame") => extension.before(request(url, { type }));
  await visit("https://news.example/a");
  await visit("https://news.example/b");
  await visit("https://plain.example/", "sub_frame");
  assert.equal(extension.early.length, 1);
  assert.deepEqual(plain(extension.early[0].js), [{ code: "first()" }]);
  assert.deepEqual(plain(extension.early[0].matches), ["*://news.example/*"]);
  assert.equal(extension.early[0].world, "MAIN");
  code = "second()";
  await visit("https://news.example/a");
  assert.deepEqual(plain(extension.early.map(({ js }) => js[0].code)), ["second()"]);
  code = "";
  await visit("https://news.example/a");
  assert.equal(extension.early.length, 0, "the shields are down");
  assert.equal(extension.sent.filter(({ type }) => type === "scripts").length, 5);
  await extension.before(request("https://news.example/x.js"));
  assert.equal(extension.sent.filter(({ type }) => type === "scripts").length, 5, "only pages need them");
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
    document: { addEventListener() {}, readyState: "complete", documentElement: element, querySelectorAll: (what) => what === "p" ? [] : elements },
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
    document: { addEventListener() {}, readyState: "complete", documentElement: element, querySelectorAll: (what) => what === "p" ? paragraphs : [] },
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

/** A page with these videos, and what its script does and tells. */
async function filmPage(videos) {
  const [sent, asked, listeners] = [[], [], {}];
  let hear;
  const element = (more = {}) => {
    const marks = new Set();
    return { id: "", classList: [], querySelectorAll: () => [], marks, toggleAttribute(name, on) { if (on) marks.add(name); else marks.delete(name); }, ...more };
  };
  const root = element();
  const body = element({ parentElement: root });
  const films = videos.map((more) => element({
    parentElement: body, isConnected: true, readyState: 4, paused: false, muted: false, volume: 1, videoWidth: 640, videoHeight: 360,
    getBoundingClientRect: () => ({ width: 360 }), ...more,
  }));
  const window = {};
  window.top = window;
  vm.runInNewContext(source("content.js"), {
    window, URL, setTimeout, clearTimeout, console, innerWidth: 360, addEventListener() {},
    location: { href: "https://news.example/" }, MutationObserver: class { observe() {} },
    document: {
      readyState: "loading", documentElement: root, fullscreenElement: null,
      addEventListener(name, listener) { listeners[name] = listener; }, querySelectorAll: () => films,
    },
    browser: { runtime: {
      onMessage: { addListener() {} },
      connectNative: () => ({ onMessage: { addListener(listener) { hear = listener; } }, postMessage: (message) => sent.push(plain(message)) }),
      sendMessage: async (message) => { asked.push(message.type); },
    } },
  });
  hear({ type: "welcome" });
  const happens = async (name) => { listeners[name](); await later(120); };
  const fill = async (on) => { hear({ type: "fill", on }); await later(5); };
  return { films, body, root, asked, happens, fill, told: () => sent.filter(({ type }) => type === "video").map(({ width, height }) => [width, height]) };
}

test("the app hears of a video that someone watches, and not of silent or small ones", async () => {
  const page = await filmPage([{}]);
  await page.happens("playing");
  page.films[0].paused = true;
  await page.happens("pause");
  assert.deepEqual(page.told(), [[640, 360]], "it is the same one while it rests");
  page.films[0].isConnected = false;
  await page.happens("emptied");
  assert.deepEqual(page.told(), [[640, 360], [0, 0]]);
  for (const other of [{ muted: true }, { volume: 0 }, { videoWidth: 0 }, { getBoundingClientRect: () => ({ width: 100 }) }]) {
    const quiet = await filmPage([other]);
    await quiet.happens("playing");
    assert.deepEqual(quiet.told(), []);
  }
});

test("the video fills the page for the small window, and nothing of that stays", async () => {
  const { films: [film], body, root, asked, happens, fill } = await filmPage([{}]);
  await happens("playing");
  await fill(true);
  assert.ok(asked.includes("fill"), "the style comes from the background script");
  assert.deepEqual([film, body, root].map(({ marks }) => [...marks].join()), ["data-fills-window", "data-around-video", "data-around-video"]);
  await fill(false);
  assert.deepEqual([film, body, root].map(({ marks }) => marks.size), [0, 0, 0]);
});

// --- youtube/ads.js ---

function youtube(hostname = "www.youtube.com", kept = new Map(), more = {}) {
  class Response { async json() { return JSON.parse(this.body); } }
  class MutationObserver { observe() {} }
  const context = vm.createContext({
    Response, MutationObserver, document: { addEventListener() {} }, reloads: 0,
    sessionStorage: { getItem: (name) => kept.get(name) ?? null, setItem: (name, value) => kept.set(name, value) }, ...more,
  });
  context.location = { hostname, reload() { context.reloads++; } };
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

const PLAYER_REQUEST = '{"videoId":"v","playbackContext":{"contentPlaybackContext":{"vis":0}}}';
const asksWithoutAds = (run, request = PLAYER_REQUEST) =>
  run(`request = ${request}; JSON.stringify(request)`).includes('"adPlaybackContext":{"pyv":true}');

test("the mobile page asks for videos without ads, so that none is held back", () => {
  const run = youtube("m.youtube.com");
  assert.equal(
    run(`JSON.stringify(${PLAYER_REQUEST})`),
    '{"videoId":"v","playbackContext":{"contentPlaybackContext":{"vis":0},"adPlaybackContext":{"pyv":true}}}',
  );
  assert.ok(asksWithoutAds(run, `{"playerRequest":${PLAYER_REQUEST}}`));
  assert.equal(run("Object.keys(request.playerRequest.playbackContext).length"), 1, "the page's own object stays as it was");
  for (const other of ['{"browseId":"x"}', "[1]", "null", '"a"', '{"playbackContext":{}}']) assert.equal(run(`JSON.stringify(${other})`), other);
  assert.equal(run('JSON.stringify({ a: 1 }, null, 1)'), '{\n "a": 1\n}');
  assert.match(run("JSON.stringify.toString()"), /native code/);
  assert.equal(asksWithoutAds(youtube("www.youtube.com")), false, "the desktop page has no such way");
});

test("members who get no ads are left alone", () => {
  const run = youtube("m.youtube.com", new Map(), { ytcfg: { get: (name) => name === "LOGGED_IN" } });
  assert.equal(asksWithoutAds(run), false);
  run(`JSON.parse('${VIDEO}')`);
  assert.equal(asksWithoutAds(run), true, "this one gets ads");
});

test("if YouTube refuses videos without ads, they are asked for as before", () => {
  const kept = new Map();
  const refused = `JSON.parse('{"playabilityStatus":{"status":"UNPLAYABLE"}}')`;
  const run = youtube("m.youtube.com", kept);
  run(refused);
  assert.equal(run("reloads"), 0, "a video that nobody can watch");
  assert.ok(asksWithoutAds(run));
  run(refused);
  assert.equal(run("reloads"), 1);
  assert.equal(asksWithoutAds(run), false);
  assert.equal(asksWithoutAds(youtube("m.youtube.com", kept)), false, "also after loading again");

  const working = youtube("m.youtube.com");
  asksWithoutAds(working);
  working(`JSON.parse('{"playabilityStatus":{"status":"OK"}}')`);
  working(refused);
  assert.equal(working("reloads"), 0, "one video of many");
  assert.ok(asksWithoutAds(working));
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
