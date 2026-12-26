// What the rules `example.com##+js(name, arguments)` of filter lists ask for: small functions
// that run in a page before its own scripts. The names and arguments are those that the lists
// use; the code was written for this browser.
//
// `/// name alias …` starts a function that rules can call, `/// trusted name …` one that only
// lists of uBlock Origin may use, and `/// shared` one for the others. See `scriptlets.rs`.

/// shared
function matcher(pattern = "") {
  const text = String(pattern).trim();
  if (text === "" || text === "*") return () => true;
  if (text.startsWith("!")) {
    const inner = matcher(text.slice(1));
    return (value) => !inner(value);
  }
  const parts = /^\/(.+)\/([a-z]*)$/.exec(text);
  if (parts) {
    const expression = new RegExp(parts[1], parts[2].replace(/[gy]/g, ""));
    return (value) => expression.test(String(value));
  }
  return (value) => String(value).includes(text);
}

/// shared
function wrap(owner, name, apply) {
  const original = owner?.[name];
  if (typeof original !== "function") return;
  // A proxy still looks like the engine's own function to a page that checks.
  owner[name] = new Proxy(original, { apply });
}

/// shared
function arm() {
  // Before anything is guarded, because this uses what may be guarded.
  if (stopScript.token) return;
  const token = stopScript.token = Math.random().toString(36).slice(2) + Math.random().toString(36).slice(2);
  addEventListener("error", (event) => {
    if (!String(event.message).includes(token)) return;
    event.preventDefault();
    event.stopImmediatePropagation();
  }, true);
}

/// shared
function stopScript() {
  throw new ReferenceError(stopScript.token);
}

/// shared
function reach(owner, path, act) {
  const dot = path.indexOf(".");
  if (dot === -1) return act(owner, path);
  const name = path.slice(0, dot);
  const rest = path.slice(dot + 1);
  const isOwner = (value) => value !== null && (typeof value === "object" || typeof value === "function");
  const now = owner[name];
  if (isOwner(now)) return reach(now, rest, act);
  if (now !== undefined) return;
  // Not there yet, so wait for it.
  const before = Object.getOwnPropertyDescriptor(owner, name);
  if (before && !before.configurable) return;
  let current = now;
  Object.defineProperty(owner, name, {
    configurable: true,
    enumerable: true,
    get() { return before?.get ? before.get.call(this) : current; },
    set(value) {
      before?.set?.call(this, value);
      current = value;
      if (isOwner(value)) reach(value, rest, act);
    },
  });
}

/// shared
function constant(word) {
  const nothing = function () {};
  const known = {
    undefined: undefined, null: null, true: true, false: false, "''": "", "": "", yes: "yes", no: "no",
    noopFunc: nothing,
    trueFunc: function () { return true; },
    falseFunc: function () { return false; },
    throwFunc: function () { throw ""; },
    noopCallbackFunc: function () { return nothing; },
    noopPromiseResolve: function () { return Promise.resolve(new Response()); },
    noopPromiseReject: function () { return Promise.reject(); },
    "[]": [], emptyArr: [], "{}": {}, emptyObj: {},
  };
  if (Object.hasOwn(known, word)) return { value: known[word] };
  if (/^-?\d+(\.\d+)?$/.test(word) && Math.abs(Number(word)) <= 0x7fff) return { value: Number(word) };
  return null;
}

/// shared
function fix(path, value) {
  reach(window, path, (owner, name) => {
    const before = Object.getOwnPropertyDescriptor(owner, name);
    if (before && !before.configurable) {
      if (before.writable) owner[name] = value;
      return;
    }
    const now = owner[name];
    // Something of another kind has the same name by chance.
    if (now !== undefined && now !== null && value !== undefined && value !== null && typeof now !== typeof value) return;
    Object.defineProperty(owner, name, { configurable: false, enumerable: true, get: () => value, set() {} });
  });
}

/// set-constant set
function setConstant(path = "", word = "") {
  const found = constant(word);
  if (path && found) fix(path, found.value);
}

/// trusted trusted-set-constant trusted-set
function trustedSetConstant(path = "", word = "") {
  if (word.startsWith("json:")) return fix(path, JSON.parse(word.slice(5)));
  if (word.startsWith("{")) return fix(path, JSON.parse(word).value);
  const found = constant(word);
  if (path && found) fix(path, found.value);
}

/// abort-on-property-read aopr
function abortOnPropertyRead(path = "") {
  if (!path) return;
  arm();
  reach(window, path, (owner, name) => {
    if (Object.getOwnPropertyDescriptor(owner, name)?.configurable === false) return;
    Object.defineProperty(owner, name, { configurable: false, get: () => stopScript(), set() {} });
  });
}

/// abort-on-property-write aopw
function abortOnPropertyWrite(path = "") {
  if (!path) return;
  arm();
  reach(window, path, (owner, name) => {
    if (Object.getOwnPropertyDescriptor(owner, name)?.configurable === false) return;
    const value = owner[name];
    delete owner[name];
    Object.defineProperty(owner, name, { configurable: false, get: () => value, set: () => stopScript() });
  });
}

/// shared
function guard(path, check) {
  arm();
  reach(window, path, (owner, name) => {
    const before = Object.getOwnPropertyDescriptor(owner, name);
    if (before && !before.configurable) return;
    let current = owner[name];
    Object.defineProperty(owner, name, {
      configurable: true,
      enumerable: true,
      get() {
        check();
        return before?.get ? before.get.call(this) : current;
      },
      set(value) {
        check();
        if (before?.set) before.set.call(this, value);
        else current = value;
      },
    });
  });
}

/// abort-current-script acs abort-current-inline-script acis
function abortCurrentScript(path = "", needle = "", context = "") {
  if (!path) return;
  const hasText = matcher(needle);
  const hasSource = matcher(context);
  const self = document.currentScript;
  guard(path, () => {
    const script = document.currentScript;
    if (!(script instanceof HTMLScriptElement) || script === self) return;
    if (context !== "" && !hasSource(script.src)) return;
    if (context === "" && script.src) return;
    if (needle === "" || hasText(script.textContent)) stopScript();
  });
}

/// abort-on-stack-trace aost
function abortOnStackTrace(path = "", needle = "") {
  if (!path) return;
  const matches = matcher(needle);
  const page = location.href.split("#")[0];
  guard(path, () => {
    const stack = String(new Error().stack);
    if (needle === "inlineScript" ? stack.includes(page) : matches(stack)) stopScript();
  });
}

/// no-window-open-if nowoif prevent-window-open window.open-defuser
function noWindowOpenIf(pattern = "", delay = "", decoy = "") {
  // Older rules begin with 1 (open what matches) or 0 (do not).
  const isOld = pattern === "0" || pattern === "1";
  const matches = matcher(isOld ? delay : pattern);
  const stops = (text) => matches(text) !== (pattern === "0" && delay !== "");
  wrap(window, "open", (original, self, given) => {
    if (!stops(given.join(" "))) return Reflect.apply(original, self, given);
    if (!isOld && delay === "" && decoy === "") return null;
    // Pages that look whether their window opened find one that does nothing.
    const nothing = new Proxy(function () {}, {
      get: (target, name) => name === "closed" ? false : name === Symbol.toPrimitive ? () => "" : nothing,
      set: () => true,
      apply: () => undefined,
    });
    return nothing;
  });
}

/// remove-node-text rmnt
function removeNodeText(node = "", pattern = "", ...more) {
  rewriteNodes(node, pattern, null, more);
}

/// trusted trusted-replace-node-text trusted-rpnt replace-node-text rpnt
function replaceNodeText(node = "", pattern = "", replacement = "", ...more) {
  rewriteNodes(node, pattern, replacement, more);
}

/// shared
function rewriteNodes(node, pattern, replacement, more) {
  if (!node || !pattern) return;
  const isNode = /^\/.+\/$/.test(node) ? matcher(node) : (name) => name === node.toLowerCase();
  const matches = matcher(pattern);
  const at = more.indexOf("condition");
  const applies = at === -1 ? () => true : matcher(more[at + 1]);
  const parts = /^\/(.+)\/([a-z]*)$/.exec(pattern);
  const wanted = parts ? new RegExp(parts[1], parts[2]) : pattern;
  const self = document.currentScript;
  const visit = (it) => {
    if (it === self || !isNode(it.nodeName.toLowerCase())) return;
    const before = it.textContent;
    if (!before || !matches(before) || !applies(before)) return;
    let after = replacement === null ? "" : before.replace(wanted, replacement.replaceAll("$now$", String(Date.now())));
    if (window.trustedTypes && it instanceof HTMLScriptElement) {
      rewriteNodes.policy ??= trustedTypes.createPolicy("rewrite", { createScript: (text) => text });
      after = rewriteNodes.policy.createScript(after);
    }
    it.textContent = after;
  };
  const visitAll = (root) => {
    visit(root);
    const nodes = document.createTreeWalker(root, NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT);
    while (nodes.nextNode()) visit(nodes.currentNode);
  };
  if (document.documentElement) visitAll(document.documentElement);
  const observer = new MutationObserver((changes) => {
    for (const { addedNodes } of changes) addedNodes.forEach(visitAll);
  });
  observer.observe(document, { childList: true, subtree: true });
  // Most of these are after what comes with the page.
  if (!more.includes("stay")) addEventListener("load", () => setTimeout(() => observer.disconnect(), 5000), { once: true });
}

/// shared
function codeOf(callback) {
  try {
    return typeof callback === "function" ? Function.prototype.toString.call(callback)
      : String(typeof callback?.handleEvent === "function" ? callback.handleEvent : callback);
  } catch {
    return "";
  }
}

/// shared
function dropTimer(name, needle, delay) {
  if (needle === "" && delay === "") return;
  const matches = matcher(needle);
  const negated = delay.startsWith("!");
  const [least, most] = delay.replace("!", "").split("-").map((it) => parseInt(it, 10));
  const inTime = (millis) => {
    if (Number.isNaN(least)) return true;
    const now = Math.trunc(Number(millis) || 0);
    return (now >= least && now <= (most ?? least)) !== negated;
  };
  wrap(window, name, (original, self, given) => {
    if (matches(codeOf(given[0])) && inTime(given[1])) given[0] = function () {};
    return Reflect.apply(original, self, given);
  });
}

/// no-setTimeout-if nostif prevent-setTimeout setTimeout-defuser
function noSetTimeoutIf(needle = "", delay = "") {
  dropTimer("setTimeout", needle, delay);
}

/// no-setInterval-if nosiif prevent-setInterval setInterval-defuser
function noSetIntervalIf(needle = "", delay = "") {
  dropTimer("setInterval", needle, delay);
}

/// no-requestAnimationFrame-if norafif prevent-requestAnimationFrame
function noRequestAnimationFrameIf(needle = "") {
  dropTimer("requestAnimationFrame", needle, "");
}

/// shared
function hurryTimer(name, needle, delay, factor) {
  const matches = matcher(needle);
  const wanted = delay === "*" ? null : parseInt(delay || "1000", 10);
  const speed = Math.min(50, Math.max(0.001, parseFloat(factor) || 0.05));
  wrap(window, name, (original, self, given) => {
    if ((wanted === null || Number(given[1]) === wanted) && matches(codeOf(given[0]))) given[1] *= speed;
    return Reflect.apply(original, self, given);
  });
}

/// adjust-setTimeout nano-stb nano-setTimeout-booster
function adjustSetTimeout(needle = "", delay = "", factor = "") {
  hurryTimer("setTimeout", needle, delay, factor);
}

/// adjust-setInterval nano-sib nano-setInterval-booster
function adjustSetInterval(needle = "", delay = "", factor = "") {
  hurryTimer("setInterval", needle, delay, factor);
}

/// addEventListener-defuser aeld prevent-addEventListener
function noListenerIf(type = "", pattern = "") {
  if (type === "" && pattern === "") return;
  const isType = /^\/.+\/$/.test(type) || type === "" ? matcher(type) : (it) => type.split("|").includes(String(it));
  const matches = matcher(pattern);
  for (const owner of [EventTarget.prototype, document]) {
    if (!Object.hasOwn(owner, "addEventListener")) continue;
    wrap(owner, "addEventListener", (original, self, given) => {
      if (isType(given[0]) && matches(codeOf(given[1]))) return undefined;
      return Reflect.apply(original, self, given);
    });
  }
}

/// shared
function requestFilter(wanted) {
  const conditions = [];
  for (const part of wanted.trim().split(/\s+/)) {
    if (!part) continue;
    const [, key, pattern] = /^(url|method|mode|credentials|cache|redirect|referrer|body):(.+)$/.exec(part) ?? [null, "url", part];
    conditions.push([key, key === "method" ? matcher(pattern.toUpperCase()) : matcher(pattern)]);
  }
  return (request) => conditions.length > 0 && conditions.every(([key, matches]) => matches(request[key] ?? ""));
}

/// shared
function describeFetch([target, options]) {
  const request = target instanceof Request ? target : null;
  const read = (name) => options?.[name] ?? request?.[name];
  return {
    url: request?.url ?? String(target), method: String(read("method") ?? "GET").toUpperCase(),
    mode: read("mode"), credentials: read("credentials"), cache: read("cache"), redirect: read("redirect"),
    referrer: read("referrer"), body: typeof options?.body === "string" ? options.body : "",
  };
}

/// shared
function standIn(word) {
  if (word === "emptyObj") return "{}";
  if (word === "emptyArr") return "[]";
  if (word === "true" || /^length:\d+/.test(word)) return "x".repeat(Math.min(100000, parseInt(word.slice(7), 10) || 20));
  return "";
}

/// no-fetch-if prevent-fetch
function noFetchIf(wanted = "", body = "") {
  const matches = requestFilter(wanted);
  wrap(window, "fetch", (original, self, given) => {
    const request = describeFetch(given);
    if (!matches(request)) return Reflect.apply(original, self, given);
    const answer = new Response(standIn(body), { status: 200, statusText: "OK" });
    Object.defineProperties(answer, { url: { value: request.url }, type: { value: request.mode === "no-cors" ? "opaque" : "basic" } });
    return Promise.resolve(answer);
  });
}

/// no-xhr-if prevent-xhr
function noXhrIf(wanted = "", body = "") {
  const matches = requestFilter(wanted);
  const stopped = new WeakMap();
  wrap(XMLHttpRequest.prototype, "open", (original, self, given) => {
    const request = { method: String(given[0]).toUpperCase(), url: String(given[1]) };
    if (matches(request)) stopped.set(self, request);
    else stopped.delete(self);
    return Reflect.apply(original, self, given);
  });
  wrap(XMLHttpRequest.prototype, "send", (original, self, given) => {
    const request = stopped.get(self);
    if (!request) return Reflect.apply(original, self, given);
    const text = standIn(body);
    const response = {
      json: () => { try { return JSON.parse(text || "{}"); } catch { return {}; } },
      arraybuffer: () => new ArrayBuffer(0),
      blob: () => new Blob([]),
      document: () => new DOMParser().parseFromString("", "text/html"),
    }[self.responseType]?.() ?? text;
    const facts = { readyState: 4, status: 200, statusText: "OK", response, responseURL: new URL(request.url, location.href).href };
    if (self.responseType === "" || self.responseType === "text") facts.responseText = text;
    setTimeout(() => {
      for (const [name, value] of Object.entries(facts)) Object.defineProperty(self, name, { configurable: true, value });
      for (const name of ["readystatechange", "load", "loadend"]) self.dispatchEvent(new Event(name));
    }, 1);
    return undefined;
  });
}

/// shared
function pruner(paths, needed) {
  const split = (text) => text.split(/\s+/).filter(Boolean).map((it) => it.split("."));
  const remove = (value, [name, ...rest]) => {
    if (value === null || typeof value !== "object") return false;
    const isAll = name === "[]" || name === "*" || name === "{}" || name === "[-]" || name === "{-}";
    let found = false;
    for (const key of isAll ? Object.keys(value) : [name]) {
      if (!Object.hasOwn(value, key)) continue;
      if (rest.length === 0) {
        delete value[key];
        found = true;
      } else if (remove(value[key], rest)) {
        found = true;
        // These mean the entry itself, not what was found in it.
        if (name === "[-]" && Array.isArray(value)) value[key] = undefined;
        if (name === "{-}") delete value[key];
      }
    }
    if (name === "[-]" && found && Array.isArray(value)) value.splice(0, value.length, ...value.filter((it) => it !== undefined));
    return found;
  };
  const has = (value, [name, ...rest]) => {
    if (value === null || typeof value !== "object") return false;
    const keys = name === "[]" || name === "*" || name === "{}" ? Object.keys(value) : [name];
    return keys.some((key) => Object.hasOwn(value, key) && (rest.length === 0 || has(value[key], rest)));
  };
  const unwanted = split(paths);
  const conditions = split(needed);
  return (value) => {
    if (!unwanted.length || !conditions.every((path) => has(value, path))) return false;
    // All of them, so not `some`.
    return unwanted.filter((path) => remove(value, path)).length > 0;
  };
}

/// json-prune
function jsonPrune(paths = "", needed = "", stack = "") {
  const prune = pruner(paths, needed);
  const isCaller = matcher(stack);
  const pruned = (value) => {
    if (value !== null && typeof value === "object" && (stack === "" || isCaller(new Error().stack))) prune(value);
    return value;
  };
  wrap(JSON, "parse", (original, self, given) => pruned(Reflect.apply(original, self, given)));
  wrap(Response.prototype, "json", (original, self, given) => Reflect.apply(original, self, given).then(pruned));
}

/// shared
function extra(more, name) {
  const at = more.indexOf(name);
  return at === -1 ? "" : more[at + 1] ?? "";
}

/// json-prune-fetch-response
function jsonPruneFetchResponse(paths = "", needed = "", ...more) {
  const prune = pruner(paths, needed);
  const wanted = extra(more, "propsToMatch");
  const matches = wanted ? requestFilter(wanted) : () => true;
  wrap(window, "fetch", (original, self, given) => {
    const answer = Reflect.apply(original, self, given);
    if (!matches(describeFetch(given))) return answer;
    return answer.then(async (response) => {
      try {
        const value = await response.clone().json();
        if (!prune(value)) return response;
        const changed = new Response(JSON.stringify(value), { status: response.status, statusText: response.statusText, headers: response.headers });
        Object.defineProperties(changed, { url: { value: response.url }, type: { value: response.type }, ok: { value: response.ok } });
        return changed;
      } catch {
        return response;
      }
    });
  });
}

/// json-prune-xhr-response
function jsonPruneXhrResponse(paths = "", needed = "", ...more) {
  const prune = pruner(paths, needed);
  const wanted = extra(more, "propsToMatch");
  const matches = wanted ? requestFilter(wanted) : () => true;
  const watched = new WeakMap();
  wrap(XMLHttpRequest.prototype, "open", (original, self, given) => {
    if (matches({ method: String(given[0]).toUpperCase(), url: String(given[1]) })) watched.set(self, null);
    else watched.delete(self);
    return Reflect.apply(original, self, given);
  });
  for (const name of ["response", "responseText"]) {
    const { get, ...rest } = Object.getOwnPropertyDescriptor(XMLHttpRequest.prototype, name);
    Object.defineProperty(XMLHttpRequest.prototype, name, {
      ...rest,
      get() {
        const value = get.call(this);
        if (!watched.has(this) || this.readyState !== 4) return value;
        const known = watched.get(this);
        if (known?.before === value) return known.after;
        let after = value;
        try {
          const content = typeof value === "string" ? JSON.parse(value) : value;
          if (prune(content)) after = typeof value === "string" ? JSON.stringify(content) : content;
        } catch {
          // Not JSON.
        }
        watched.set(this, { before: value, after });
        return after;
      },
    });
  }
}

/// shared
function repeatOnChange(act, when) {
  const start = () => {
    act();
    let waiting = false;
    const observer = new MutationObserver(() => {
      if (waiting) return;
      waiting = true;
      requestAnimationFrame(() => {
        waiting = false;
        act();
      });
    });
    observer.observe(document, { childList: true, subtree: true, attributes: /\bstay\b/.test(when), });
    if (!/\bstay\b/.test(when)) addEventListener("load", () => setTimeout(() => observer.disconnect(), 5000), { once: true });
  };
  if (/\bcomplete\b/.test(when) && document.readyState !== "complete") addEventListener("load", start, { once: true });
  else if (!/\basap\b/.test(when) && document.readyState === "loading") document.addEventListener("DOMContentLoaded", start, { once: true });
  else start();
}

/// remove-attr ra
function removeAttr(names = "", selector = "", when = "") {
  const wanted = names.split(/\s*\|\s*/).filter(Boolean);
  const found = selector || wanted.map((name) => `[${name}]`).join(",");
  if (!wanted.length) return;
  repeatOnChange(() => {
    for (const element of document.querySelectorAll(found)) wanted.forEach((name) => element.removeAttribute(name));
  }, when);
}

/// remove-class rc
function removeClass(names = "", selector = "", when = "") {
  const wanted = names.split(/\s*\|\s*/).filter(Boolean);
  const found = selector || wanted.map((name) => `.${CSS.escape(name)}`).join(",");
  if (!wanted.length) return;
  repeatOnChange(() => {
    for (const element of document.querySelectorAll(found)) element.classList.remove(...wanted);
  }, when);
}

/// noeval silent-noeval
function noEval() {
  wrap(window, "eval", () => undefined);
}

/// noeval-if prevent-eval-if
function noEvalIf(needle = "") {
  const matches = matcher(needle);
  const original = window.eval;
  // Not a proxy: a call through one would lose what `eval` returns to its caller's names.
  window.eval = function (code) { return matches(code) ? undefined : original(code); };
  window.eval.toString = () => original.toString();
}

/// nowebrtc
function noWebRtc() {
  for (const name of ["RTCPeerConnection", "webkitRTCPeerConnection"]) {
    if (!(name in window)) continue;
    const nothing = function () {};
    window[name] = new Proxy(nothing, { construct: () => ({ close() {}, createDataChannel() {}, createOffer() {}, setRemoteDescription() {} }) });
  }
}

/// window-close-if close-window
function windowCloseIf(pattern = "") {
  if (window === top && matcher(pattern)(location.pathname + location.search)) window.close();
}

/// alert-buster
function alertBuster() {
  window.alert = () => {};
}

/// disable-newtab-links
function disableNewtabLinks() {
  document.addEventListener("click", (event) => {
    if (event.target.closest?.("a[target=_blank]")) event.preventDefault();
  }, true);
}

/// popads-dummy popads
function popadsDummy() {
  for (const name of ["PopAds", "popns"]) {
    delete window[name];
    Object.defineProperty(window, name, { value: {} });
  }
}

/// prevent-refresh refresh-defuser
function preventRefresh(delay = "") {
  const stop = () => {
    const refresh = document.querySelector("meta[http-equiv=refresh i][content]");
    if (!refresh) return;
    setTimeout(() => window.stop(), Math.max(0, (parseInt(delay || refresh.content, 10) || 0) * 1000 - 100));
  };
  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", stop, { once: true });
  else stop();
}

/// href-sanitizer
function hrefSanitizer(selector = "", source = "text") {
  if (!selector) return;
  const read = (link) => {
    if (source === "text") return link.textContent.trim();
    if (/^\[.+\]$/.test(source)) return link.getAttribute(source.slice(1, -1)) ?? "";
    let value = link.href;
    for (const step of source.split(/\s+/)) {
      if (step.startsWith("?")) value = new URL(value, location.href).searchParams.get(step.slice(1)) ?? "";
      else if (step === "-base64") value = atob(value);
      else if (step.startsWith("#")) value = new URL(value, location.href).hash.slice(1);
      else return "";
    }
    return value;
  };
  repeatOnChange(() => {
    for (const link of document.querySelectorAll(selector)) {
      try {
        const address = new URL(read(link));
        if (/^https?:$/.test(address.protocol) && link.href !== address.href) link.href = address.href;
      } catch {
        // Not an address.
      }
    }
  }, "stay");
}

/// shared
function storedWord(word) {
  const known = [
    "", "undefined", "null", "true", "false", "yes", "no", "y", "n", "t", "f", "on", "off", "ok", "accept", "accepted", "allow",
    "allowed", "agree", "agreed", "approved", "deny", "denied", "decline", "declined", "reject", "rejected", "closed", "close",
    "dismiss", "dismissed", "hide", "hidden", "necessary", "required", "essential", "nonessential", "done", "set", "enabled",
    "disabled", "disable", "enable", "essentialonly", "disagree", "notaccepted", "notapproved", "checked", "unchecked", "never", "default", "nonessentialdenied", "{}", "[]", "\"\"", "emptyObj", "emptyArr",
  ];
  if (word === "emptyObj") return "{}";
  if (word === "emptyArr") return "[]";
  return known.some((it) => it.toLowerCase() === word.toLowerCase()) || (/^\d+$/.test(word) && Number(word) <= 0x7fff) ? word : null;
}

/// shared
function writeCookie(name, value, seconds, path) {
  if (document.cookie.split(/;\s*/).includes(`${name}=${value}`)) return;
  const parts = [`${name}=${value}`, `path=${path || "/"}`];
  if (seconds) parts.push(`expires=${new Date(Date.now() + seconds * 1000).toUTCString()}`);
  if (name.startsWith("__Host-") || name.startsWith("__Secure-")) parts.push("secure");
  document.cookie = parts.join("; ");
}

/// set-cookie
function setCookie(name = "", value = "", path = "") {
  if (name && storedWord(value) !== null) writeCookie(name, value, 0, path === "none" ? "" : path);
}

/// shared
function filled(value) {
  return value.replaceAll("$now$", String(Date.now()))
    .replaceAll("$currentISODate$", new Date().toISOString())
    .replaceAll("$currentDate$", String(new Date()));
}

/// trusted trusted-set-cookie
function trustedSetCookie(name = "", value = "", duration = "", path = "") {
  const seconds = { "1day": 86400, "1year": 31536000 }[duration] ?? (parseInt(duration, 10) || 0);
  if (name) writeCookie(name, filled(value), seconds, path === "none" ? "" : path);
}

/// remove-cookie cookie-remover
function removeCookie(pattern = "") {
  const matches = matcher(pattern);
  const remove = () => {
    for (const cookie of document.cookie.split(/;\s*/)) {
      const name = cookie.split("=")[0].trim();
      if (!name || !matches(name)) continue;
      const labels = location.hostname.split(".");
      const domains = ["", ...labels.map((_, index) => `; domain=.${labels.slice(index).join(".")}`)];
      for (const domain of domains) {
        document.cookie = `${name}=; max-age=0${domain}`;
        document.cookie = `${name}=; max-age=0; path=/${domain}`;
      }
    }
  };
  remove();
  addEventListener("beforeunload", remove);
}

/// shared
function store(area, key, value) {
  if (value === "$remove$") area.removeItem(key);
  else if (key) area.setItem(key, value);
}

/// set-local-storage-item
function setLocalStorageItem(key = "", value = "") {
  const word = value === "$remove$" ? value : storedWord(value);
  if (word !== null) store(localStorage, key, word);
}

/// set-session-storage-item
function setSessionStorageItem(key = "", value = "") {
  const word = value === "$remove$" ? value : storedWord(value);
  if (word !== null) store(sessionStorage, key, word);
}

/// trusted trusted-set-local-storage-item
function trustedSetLocalStorageItem(key = "", value = "") {
  store(localStorage, key, filled(value));
}

/// trusted trusted-set-session-storage-item
function trustedSetSessionStorageItem(key = "", value = "") {
  store(sessionStorage, key, filled(value));
}

/// trusted trusted-click-element
function trustedClickElement(selectors = "", condition = "", delay = "") {
  if (condition) {
    const [, isNot, kind, pattern] = /^(!?)(cookie|localStorage):(.+)$/.exec(condition) ?? [];
    if (!kind) return;
    const matches = matcher(pattern);
    const texts = kind === "cookie" ? document.cookie.split(/;\s*/) : Object.keys(localStorage);
    if (texts.some((text) => matches(text)) === Boolean(isNot)) return;
  }
  const waiting = selectors.split(/\s*,\s*(?![^(\[]*[)\]])/).filter(Boolean);
  const pause = parseInt(delay, 10) || 1;
  const find = (selector) => {
    // `>>>` leads into a shadow tree.
    let root = document;
    let found = null;
    for (const part of selector.split(/\s*>>>\s*/)) {
      found = root?.querySelector(part);
      root = found?.shadowRoot;
    }
    return found;
  };
  const end = Date.now() + 10000 + pause;
  const next = () => {
    if (!waiting.length || Date.now() > end) return;
    const element = find(waiting[0]);
    if (element) {
      waiting.shift();
      element.click();
    }
    setTimeout(next, element ? pause : 100);
  };
  setTimeout(next, pause);
}
