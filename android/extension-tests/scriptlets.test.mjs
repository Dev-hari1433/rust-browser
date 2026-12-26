// Runs what filter lists ask for by name: `node --test android/extension-tests/*.mjs`.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import vm from "node:vm";

const code = readFileSync(new URL("../../crates/browser-net/scriptlets/scriptlets.js", import.meta.url), "utf8");

/** A page in which `call` ran first, with what `more` adds to its window. */
function page(call, more = {}) {
  const opened = [];
  const window = { opened, console, URL, open: (...given) => { opened.push(given); return { name: "window" }; }, ...more };
  window.window = window;
  const listeners = [];
  window.addEventListener = (type, listener) => listeners.push(listener);
  window.document = { currentScript: null, ...more.document };
  window.location = { href: "https://site.example/" };
  window.setTimeout = more.setTimeout ?? ((action) => action());
  const context = vm.createContext(window);
  vm.runInContext("var window = globalThis; class HTMLScriptElement {} class Response { async json() { return JSON.parse(this.text) } } class Request {}", context);
  vm.runInContext(`(() => {\n${code}\n${call}\n})();`, context);
  return { run: (text) => vm.runInContext(text, context), opened, listeners };
}

test("values can be fixed before the page makes the objects around them", () => {
  const { run } = page('setConstant("ads.player.enabled", "false"); setConstant("ads.count", "0"); setConstant("blocked", "falseFunc");');
  assert.equal(run("var ads = { player: { enabled: true }, count: 5 }; ads.player.enabled = true; ads.player.enabled"), false);
  assert.equal(run("ads.count = 7; ads.count"), 0);
  assert.equal(run("blocked()"), false);
  assert.equal(run("ads = { player: { enabled: true, other: 1 } }; ads.player.enabled + ',' + ads.player.other"), "false,1");
});

test("a script ends when it touches what it may not", () => {
  const { run, listeners } = page('abortOnPropertyRead("adblockCheck"); abortOnPropertyWrite("popunder.run");');
  assert.throws(() => run("adblockCheck"), { name: "ReferenceError" });
  assert.throws(() => run("var popunder = {}; popunder.run = 1;"), { name: "ReferenceError" });
  assert.equal(run("typeof popunder"), "object");
  assert.equal(listeners.length, 1, "the page hears nothing of it");
});

test("only a script with that text ends", () => {
  const { run } = page('abortCurrentScript("Math.random", "adUrl");');
  const inScript = (text) => {
    run(`document.currentScript = Object.assign(new HTMLScriptElement(), { src: "", textContent: ${JSON.stringify(text)} });`);
    return () => run("typeof Math.random()");
  };
  assert.equal(inScript("shuffle()")(), "number");
  assert.throws(inScript("var adUrl = 1"), { name: "ReferenceError" });
});

test("windows are kept from opening by their address", () => {
  const all = page("noWindowOpenIf();");
  assert.equal(all.run("open('https://ad.example')"), null);
  const some = page('noWindowOpenIf("/ad\\\\.example/");');
  assert.equal(some.run("open('https://ad.example')"), null);
  assert.equal(some.run("open('https://help.example').name"), "window");
  assert.equal(some.opened.length, 1);
  const others = page('noWindowOpenIf("!help.example");');
  assert.equal(others.run("open('https://ad.example')"), null);
  assert.equal(others.run("open('https://help.example').name"), "window");
  const decoy = page('noWindowOpenIf("", "10", "obj");');
  assert.equal(decoy.run("const it = open('https://ad.example'); it.document.write('x'); it.focus(); it.closed"), false);
});

test("timers are left out or hurried by what they do and when", () => {
  const started = [];
  const setTimeout = (action, millis) => { started.push([String(action).includes("ad"), millis]); };
  const { run } = page('noSetTimeoutIf("showAd", "3000"); adjustSetTimeout("countdown", "1000", "0.1");', { setTimeout });
  run("setTimeout(function () { ad.showAd() }, 3000); setTimeout(function () { ad.showAd() }, 10); setTimeout(function () { countdown() }, 1000);");
  assert.deepEqual(started, [[false, 3000], [true, 10], [false, 100]]);
});

test("ads are cut out of what a page reads", async () => {
  const { run } = page('jsonPrune("ads list.[].ad", "video");');
  assert.equal(run('JSON.stringify(JSON.parse(\'{"video":1,"ads":[1],"list":[{"ad":1,"id":2},{"id":3}]}\'))'), '{"video":1,"list":[{"id":2},{"id":3}]}');
  assert.equal(run('JSON.stringify(JSON.parse(\'{"ads":[1]}\'))'), '{"ads":[1]}', "only where the rest fits");
});

test("cookies and stored settings only take harmless values, unless the list is trusted", () => {
  const document = { cookie: "" };
  const items = [];
  const localStorage = { setItem: (...item) => items.push(item) };
  page('setCookie("consent", "accepted"); setLocalStorageItem("seen", "true"); setLocalStorageItem("token", "secret"); trustedSetLocalStorageItem("token", "abc");', { document, localStorage });
  assert.deepEqual(items, [["seen", "true"], ["token", "abc"]]);
  const { run } = page('setCookie("session", "stolen");');
  assert.equal(run("document.cookie"), undefined);
});
