"use strict";

// Only there while the developer tools are on: passes on what the page writes to its console.

{
  const page = window.wrappedJSObject;
  const report = (level, message) => {
    if (globalThis.reportToApp) globalThis.reportToApp(level, message);
    // This script was faster than content.js.
    else (globalThis.unreported ??= []).push([level, message]);
  };
  const text = (value) => {
    try {
      return typeof value === "object" && value !== null ? JSON.stringify(value) ?? String(value) : String(value);
    } catch {
      return "[object]";
    }
  };
  for (const level of ["debug", "log", "info", "warn", "error"]) {
    const original = page.console[level];
    page.console[level] = exportFunction((...values) => {
      report(level, values.map(text).join(" "));
      // Not `original.apply`: the page may not look into an array of this script, and its
      // own script would end there.
      Reflect.apply(original, page.console, values);
    }, page);
  }
  window.addEventListener("error", (event) => report("error", `${event.message} (${event.filename}:${event.lineno})`));
}
