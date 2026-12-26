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
  if (answer) tell({ type: "hello", tab: answer.tab });
}, () => {});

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

if (document.readyState === "loading") {
  document.addEventListener("DOMContentLoaded", watch, { once: true });
} else {
  watch();
}

// --- For console.js ---

globalThis.reportToApp = (level, message) => tell({ type: "console", level, message: message.slice(0, 4000) });
globalThis.unreported?.forEach(([level, message]) => globalThis.reportToApp(level, message));
