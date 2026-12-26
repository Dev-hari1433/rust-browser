"use strict";

// Runs in every page and frame, unseen by its scripts.

const isTop = window === window.top;

// What the app hears from the page itself. Frames only talk to the background script.
const port = isTop ? browser.runtime.connectNative("page") : null;

// The engine drops what is sent before the app listens. The app says when it does.
let unsent = [];

port?.onMessage.addListener((message) => {
  if (message.type === "welcome" && unsent) {
    const messages = unsent;
    unsent = null;
    messages.forEach((unsentMessage) => port.postMessage(unsentMessage));
  }
  if (message.type === "fill") fill(message.on);
  if (message.type === "read") port.postMessage({ type: "html", id: message.id, html: read(message.limit) });
});

function tell(message) {
  if (!port) return;
  if (!unsent) port.postMessage(message);
  else if (unsent.length < 1000) unsent.push(message);
}

function read(limit) {
  const doctype = document.doctype ? new XMLSerializer().serializeToString(document.doctype) : "";
  const html = doctype + document.documentElement.outerHTML;
  return html.length <= limit ? html : null;
}

browser.runtime.sendMessage({ type: "hello" }).then((answer) => {
  if (!answer) return;
  tell({ type: "hello", tab: answer.tab });
  if (answer.scriptless) whenParsed(showNoscript);
}, () => {});

function whenParsed(action) {
  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", action, { once: true });
  else action();
}

// --- Pages without scripts ---

/**
 * The header that keeps the scripts out does not tell the engine to show what the page has for
 * people without them, which is only a text to it.
 */
function showNoscript() {
  for (const hidden of document.querySelectorAll("noscript")) {
    const { head, body } = new DOMParser().parseFromString(hidden.textContent, "text/html");
    const shown = document.createElement("span");
    shown.append(...head.childNodes, ...body.childNodes);
    hidden.replaceWith(shown);
  }
}

// --- Hiding what remains of ads ---

const known = new Set();
let classes = [];
let ids = [];
let timer = null;

function note(kind, name) {
  const key = kind + name;
  if (!name || known.has(key)) return;
  known.add(key);
  (kind === "." ? classes : ids).push(name);
}

function collect(element) {
  note("#", element.id);
  for (const name of element.classList) note(".", name);
}

function collectAll(root) {
  collect(root);
  for (const element of root.querySelectorAll("[id], [class]")) collect(element);
}

function send() {
  timer = null;
  if (!classes.length && !ids.length) return;
  browser.runtime.sendMessage({ type: "names", classes, ids }).catch(() => {});
  classes = [];
  ids = [];
}

const soon = () => { timer ??= setTimeout(send, 100); };

function watch() {
  collectAll(document.documentElement);
  soon();
  new MutationObserver((changes) => {
    for (const { type, target, addedNodes } of changes) {
      if (type === "attributes") collect(target);
      for (const node of addedNodes) {
        if (node.nodeType === Node.ELEMENT_NODE) collectAll(node);
      }
    }
    if (classes.length || ids.length) soon();
  }).observe(document, { subtree: true, childList: true, attributes: true, attributeFilter: ["class", "id"] });
}

whenParsed(watch);

// --- The site's icon ---

/** The best picture for a small tile: one made for home screens, or else the largest. */
function icon() {
  const links = [...document.querySelectorAll("link[rel~='icon' i], link[rel='apple-touch-icon' i], link[rel='apple-touch-icon-precomposed' i]")];
  const size = (link) => {
    if (/apple/i.test(link.rel)) return 180;
    if (link.type === "image/svg+xml" || link.sizes?.contains("any")) return 128;
    return Math.max(16, ...[...(link.sizes ?? [])].map((it) => parseInt(it, 10) || 0));
  };
  // Beyond what a tile shows, larger only means slower.
  const worth = (link) => { const it = size(link); return it > 256 ? 100 : it; };
  const best = links.filter((link) => /^https?:/.test(link.href)).sort((a, b) => worth(b) - worth(a))[0];
  return best?.href ?? new URL("/favicon.ico", location.href).href;
}

if (isTop) {
  // Not before the page itself is there.
  const report = () => browser.runtime.sendMessage({ type: "icon", icon: icon() }).catch(() => {});
  if (document.readyState === "complete") report();
  else addEventListener("load", report, { once: true });
}

// --- Skipping in a video ---

/** The video that fills the screen, or else one that plays, or the longest of those that rest. */
function currentVideo() {
  const videos = [...document.querySelectorAll("video, audio")].filter((it) => it.readyState > 0);
  const full = document.fullscreenElement;
  const inFull = videos.filter((it) => full && (it === full || full.contains(it)));
  const among = inFull.length ? inFull : videos;
  return among.find((it) => !it.paused) ?? among.filter((it) => it.currentTime > 0).sort((a, b) => b.duration - a.duration)[0];
}

browser.runtime.onMessage.addListener((message) => {
  if (message.type !== "skip") return;
  const video = currentVideo();
  if (!video) return;
  const end = Number.isFinite(video.duration) ? video.duration : Infinity;
  video.currentTime = Math.min(end, Math.max(0, video.currentTime + message.seconds));
});

// --- The small window for videos ---

/** The video that someone watches in the page, not in full screen. */
let watched = null;
let filling = false;
/** What is marked while the video fills the page. */
let marked = [];

const isWatched = (video) => !video.paused && !video.muted && video.volume > 0 && video.readyState > 0 && video.videoWidth > 0
  // Not a small one at the side.
  && video.getBoundingClientRect().width >= innerWidth / 2;

/** Tells the app the size of the video, before it is left: then it is too late to ask. */
function lookForVideo() {
  const found = [...document.querySelectorAll("video")].find(isWatched);
  const before = `${watched?.width} ${watched?.height}`;
  if (found) watched = { video: found, width: found.videoWidth, height: found.videoHeight };
  // One that rests is still the one.
  else if (watched && !(watched.video.isConnected && watched.video.readyState > 0)) watched = null;
  if (before !== `${watched?.width} ${watched?.height}`) tell({ type: "video", width: watched?.width ?? 0, height: watched?.height ?? 0 });
  // Another one follows in the small window.
  if (filling && found && marked[0] !== found) mark(found);
}

function mark(video) {
  marked.forEach((element) => {
    element.toggleAttribute("data-fills-window", false);
    element.toggleAttribute("data-around-video", false);
  });
  marked = [];
  for (let element = video; element; element = element.parentElement) marked.push(element);
  marked.forEach((element, index) => element.toggleAttribute(index ? "data-around-video" : "data-fills-window", true));
}

/** Lets the video cover the page, because the window is too small for anything else. */
async function fill(on) {
  filling = on;
  if (!on) return mark(null);
  await browser.runtime.sendMessage({ type: "fill" }).catch(() => {});
  if (filling && watched) mark(watched.video);
}

if (isTop) {
  let soonLook = null;
  const look = () => { soonLook ??= setTimeout(() => { soonLook = null; lookForVideo(); }, 100); };
  // Events of media do not rise to the document, but can be caught on their way down.
  for (const name of ["playing", "pause", "volumechange", "resize", "emptied"]) document.addEventListener(name, look, true);
}

// --- Offering the reader mode ---

/** Whether most of the page is one long text, as in an article. */
function hasArticle() {
  if (location.pathname === "/") return false;
  let length = 0;
  for (const paragraph of document.querySelectorAll("p")) {
    // Hidden ones have no boxes.
    const text = paragraph.textContent.trim().length;
    if (text >= 140 && !paragraph.closest("li, nav, aside, footer") && paragraph.getClientRects().length) length += text;
    if (length >= 2000) return true;
  }
  return false;
}

if (isTop) {
  const offer = () => { if (hasArticle()) tell({ type: "article", url: location.href }); };
  if (document.readyState === "complete") offer();
  else addEventListener("load", offer, { once: true });
}

// --- For console.js ---

globalThis.reportToApp = (level, message) => tell({ type: "console", level, message: message.slice(0, 4000) });
globalThis.unreported?.forEach(([level, message]) => globalThis.reportToApp(level, message));
