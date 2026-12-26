"use strict";

// Runs in YouTube's own world before its scripts. YouTube sends its ads together with the
// video, so no request can be blocked without losing the video as well. What can be done is
// to take the ads out of the answers before the player reads them.

(() => {
  if (window.rustBrowserCutsAds) return;
  Object.defineProperty(window, "rustBrowserCutsAds", { value: true });

  const AD_FIELDS = ["adPlacements", "playerAds", "adSlots", "adBreakHeartbeatParams"];

  // --- Asking for videos without ads ---

  // A video that comes with ads is held back by the server for as long as these would have
  // played, whether they are shown or not. So the mobile page asks for it the way it does for a
  // video that is promoted itself, which gets no ads and starts at once. The desktop page has no
  // such way: there the server either ignores it or refuses the video.
  const CAN_ASK = /^(m|music)\.youtube\.com$/.test(window.location?.hostname ?? "");
  const REFUSED = "rust-browser-plain-requests";

  const remembered = () => { try { return Boolean(window.sessionStorage.getItem(REFUSED)); } catch { return true; } };
  let isAsking = CAN_ASK && !remembered();
  let hasAsked = false;
  let hasWorked = false;
  let hasSeenAds = false;

  /** Members who pay get no ads, but would lose the better picture. */
  const mayGetAds = () => hasSeenAds || !window.ytcfg?.get?.("LOGGED_IN");

  const withoutAds = (request) => ({
    ...request, playbackContext: { ...request.playbackContext, adPlaybackContext: { pyv: true } },
  });

  /** A copy of what the page is about to send, if that asks for a video. */
  function ask(request) {
    if (!isAsking || request === null || typeof request !== "object" || Array.isArray(request)) return request;
    const isForVideo = (it) => it?.playbackContext?.contentPlaybackContext && !it.playbackContext.adPlaybackContext;
    const part = isForVideo(request) ? null : ["playerRequest"].find((name) => isForVideo(request[name]));
    if (part === undefined || !mayGetAds()) return request;
    hasAsked = true;
    return part === null ? withoutAds(request) : { ...request, [part]: withoutAds(request[part]) };
  }

  /** Should YouTube ever refuse videos that are asked for like this, it is over with that. */
  function check(answer) {
    const status = answer.playabilityStatus?.status;
    if (!hasAsked || hasWorked || !isAsking || !status) return;
    if (status === "OK") hasWorked = true;
    if (status !== "UNPLAYABLE" && status !== "ERROR") return;
    isAsking = false;
    window.sessionStorage.setItem(REFUSED, "1");
    window.location.reload();
  }

  /** Removes the ads from the description of a video, wherever it is in an answer. */
  function cut(answer) {
    if (answer === null || typeof answer !== "object") return answer;
    if (Array.isArray(answer)) {
      // Several answers at once. Longer lists hold other things.
      if (answer.length <= 20) answer.forEach(cut);
      return answer;
    }
    for (const field of AD_FIELDS) {
      if (!(field in answer)) continue;
      hasSeenAds = true;
      delete answer[field];
    }
    check(answer);
    if (answer.playerResponse) cut(answer.playerResponse);
    if (answer.response?.playerResponse) cut(answer.response.playerResponse);
    // Shorts: ads are entries among the videos.
    const reel = answer.reelWatchSequenceResponse ?? answer;
    if (Array.isArray(reel.entries)) {
      reel.entries = reel.entries.filter((entry) => !entry?.command?.reelWatchEndpoint?.adClientParams?.isAd);
    }
    return answer;
  }

  /** The same without ever failing: a video with ads is better than none. */
  function safely(answer) {
    try {
      return cut(answer);
    } catch {
      return answer;
    }
  }

  /** Replaces a function so that even its source looks as before. */
  function wrap(owner, name, handler) {
    owner[name] = new Proxy(owner[name], { apply: handler });
  }

  if (CAN_ASK) {
    wrap(JSON, "stringify", (stringify, self, [value, ...more]) => {
      let wanted = value;
      try {
        wanted = ask(value);
      } catch {
        // Then it is sent as it is.
      }
      return Reflect.apply(stringify, self, [wanted, ...more]);
    });
  }
  wrap(JSON, "parse", (parse, self, args) => safely(Reflect.apply(parse, self, args)));
  wrap(Response.prototype, "json", (json, self, args) => Reflect.apply(json, self, args).then(safely));

  // The first video of a page is written into the page itself.
  for (const name of ["ytInitialPlayerResponse", "playerResponse"]) {
    let value = safely(window[name]);
    try {
      Object.defineProperty(window, name, {
        configurable: true,
        enumerable: true,
        get: () => value,
        set: (next) => { value = safely(next); },
      });
    } catch {
      // Already defined for good. The answers that follow are still cut.
    }
  }

  // --- What gets through all the same ---

  const PLAYER = ".html5-video-player";
  const SKIP = [
    ".ytp-skip-ad-button",
    ".ytp-ad-skip-button",
    ".ytp-ad-skip-button-modern",
    ".ytp-ad-overlay-close-button",
    "button.ytm-skip-ad-button",
  ].join(",");
  const COMPLAINT = "ytd-enforcement-message-view-model, ytm-enforcement-message-view-model";

  /** The video whose sound was turned off for an ad, and how it was before. */
  let hushed = null;
  /** The ad that was already sent to its end. */
  let passed = null;

  function passAd() {
    const player = document.querySelector(PLAYER);
    const video = player?.querySelector("video");
    const isAd = Boolean(player?.matches(".ad-showing, .ad-interrupting"));
    if (!isAd) {
      if (hushed) {
        hushed.video.muted = hushed.muted;
        hushed = null;
        passed = null;
      }
      return;
    }
    player.querySelectorAll(SKIP).forEach((button) => button.click());
    if (!video) return;
    if (!hushed) hushed = { video, muted: video.muted };
    video.muted = true;
    // Only a clip with a known length has an end to go to. A live stream has none. Once is
    // enough: a clip that does not go there would otherwise be asked for ever.
    const clip = `${video.currentSrc} ${video.duration}`;
    if (clip !== passed && Number.isFinite(video.duration) && video.duration > 0) {
      passed = clip;
      video.currentTime = video.duration;
    }
  }

  /** The message that ad blockers are not allowed stops the video. */
  function dropComplaint() {
    const complaint = document.querySelector(COMPLAINT);
    if (!complaint) return;
    (complaint.closest("tp-yt-paper-dialog, ytm-dialog, dialog") ?? complaint).remove();
    document.querySelectorAll("tp-yt-iron-overlay-backdrop, .dialog-backdrop").forEach((it) => it.remove());
    document.documentElement.style.removeProperty("overflow");
    document.body?.style.removeProperty("overflow");
    const video = document.querySelector(`${PLAYER} video`);
    if (video?.paused) video.play().catch(() => {});
  }

  let due = false;
  function look() {
    if (due) return;
    due = true;
    setTimeout(() => {
      due = false;
      passAd();
      dropComplaint();
    }, 100);
  }

  new MutationObserver(look)
    .observe(document, { subtree: true, childList: true, attributes: true, attributeFilter: ["class"] });
  // The length of an ad is only known after its first bytes.
  document.addEventListener("loadedmetadata", look, true);
  document.addEventListener("timeupdate", () => { if (hushed) look(); }, true);
})();
