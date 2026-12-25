# Progress

The plan and its gates are in [PRODUCTION_PLAN.md](PRODUCTION_PLAN.md). The first attempt, on
Servo, is in the history of `main` and in pull request 3.

## Milestone 1: real pages on a real phone

- [x] Spike: GeckoView 162 alone in a minified ARM64 app, every library ready for 16 KB pages
- [x] `EnginePort` and `GeckoEngine`, address bar, search, progress, Back, Reload, Stop
- [x] Error pages with technical details and "Copy error report"
- [x] 15-second watchdog, page crash recovery, restart into a new process
- [x] Panics and exceptions contained (R7, R8a to R8d)
- [x] Servo, the local proxy and the patched crates removed
- [ ] **Gate 1 on Hari's phone**

Not in this milestone, on purpose: tabs, history, bookmarks, choosing a search engine, dialogs
of pages (`alert`, `<select>`, passwords), permissions such as location, downloads, ad blocking.
