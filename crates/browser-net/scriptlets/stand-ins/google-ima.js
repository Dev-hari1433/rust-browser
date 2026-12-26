// Stands in for Google's advertising library for video players. It says that there is no ad, so
// that a player goes on with its video. Written for this browser, after the public interface.
(() => {
  if (window.google?.ima?.VERSION) return;
  const nothing = () => {};
  class Target {
    #listeners = new Map();
    addEventListener(types, listener, _options, scope) {
      for (const type of [types].flat()) {
        if (!this.#listeners.has(type)) this.#listeners.set(type, new Map());
        this.#listeners.get(type).set(listener, scope);
      }
    }
    removeEventListener(types, listener) {
      for (const type of [types].flat()) this.#listeners.get(type)?.delete(listener);
    }
    send(event) {
      for (const [listener, scope] of this.#listeners.get(event.type) ?? []) {
        try {
          if (typeof listener === "function") listener.call(scope ?? this, event);
          else listener?.handleEvent?.(event);
        } catch (error) {
          console.error(error);
        }
      }
    }
  }
  // Whatever a player asks one of these for is a function that does nothing.
  const lenient = (Type) => new Proxy(Type, {
    construct(target, given, newTarget) {
      return new Proxy(Reflect.construct(target, given, newTarget), {
        get: (object, name) => {
          const value = Reflect.get(object, name, object);
          if (typeof value === "function") return value.bind(object);
          return value !== undefined || typeof name === "symbol" || name === "then" ? value : nothing;
        },
      });
    },
  });
  const AdErrorEvent = class {
    static Type = { AD_ERROR: "adError" };
    type = "adError";
    constructor(context) { this.context = context; }
    getError() {
      return {
        getErrorCode: () => 1009, getVastErrorCode: () => 303, getMessage: () => "No ads", getInnerError: () => null,
        getType: () => "adLoadError", toString: () => "AdError 1009: No ads",
      };
    }
    getUserRequestContext() { return this.context; }
  };
  const names = [
    "AD_BREAK_READY", "AD_BUFFERING", "AD_CAN_PLAY", "AD_METADATA", "AD_PROGRESS", "ALL_ADS_COMPLETED", "CLICK", "COMPLETE",
    "CONTENT_PAUSE_REQUESTED", "CONTENT_RESUME_REQUESTED", "DURATION_CHANGE", "EXPANDED_CHANGED", "FIRST_QUARTILE", "IMPRESSION",
    "INTERACTION", "LINEAR_CHANGED", "LOADED", "LOG", "MIDPOINT", "PAUSED", "RESUMED", "SKIPPABLE_STATE_CHANGED", "SKIPPED",
    "STARTED", "THIRD_QUARTILE", "USER_CLOSE", "VIDEO_CLICKED", "VIDEO_ICON_CLICKED", "VIEWABLE_IMPRESSION", "VOLUME_CHANGED", "VOLUME_MUTED",
  ];
  const camel = (name) => name.toLowerCase().replace(/_(.)/g, (_, letter) => letter.toUpperCase());
  class AdsLoader extends Target {
    settings = settings;
    getSettings() { return settings; }
    getVersion() { return ima.VERSION; }
    requestAds(_request, context) {
      setTimeout(() => this.send(new AdErrorEvent(context)), 0);
    }
    contentComplete() {}
    destroy() {}
  }
  class Settings {
    getNumRedirects() { return 0; }
    getLocale() { return "en"; }
    getPlayerType() { return ""; }
    getPlayerVersion() { return ""; }
    isCookiesEnabled() { return false; }
    getDisableCustomPlaybackForIOS10Plus() { return false; }
  }
  const settings = new (lenient(Settings))();
  const ima = {
    VERSION: "3.0.0",
    settings,
    ImaSdkSettings: Object.assign(lenient(Settings), {
      CompanionBackfillMode: { ALWAYS: "always", ON_MASTER_AD: "on_master_ad" }, VpaidMode: { DISABLED: 0, ENABLED: 1, INSECURE: 2 },
    }),
    AdDisplayContainer: lenient(class { initialize() {} destroy() {} }),
    AdsLoader: lenient(AdsLoader),
    AdsManager: lenient(Target),
    AdsRequest: class { setAdWillAutoPlay() {} setAdWillPlayMuted() {} setContinuousPlayback() {} },
    AdsRenderingSettings: class {},
    AdErrorEvent,
    AdError: Object.assign(class {}, { ErrorCode: {}, Type: { AD_LOAD: "adLoadError", AD_PLAY: "adPlayError" } }),
    AdEvent: Object.assign(class {}, { Type: Object.fromEntries(names.map((name) => [name, camel(name)])) }),
    AdsManagerLoadedEvent: Object.assign(class {}, { Type: { ADS_MANAGER_LOADED: "adsManagerLoaded" } }),
    ViewMode: { FULLSCREEN: "fullscreen", NORMAL: "normal" },
    UiElements: { AD_ATTRIBUTION: "adAttribution", COUNTDOWN: "countdown" },
    OmidAccessMode: { DOMAIN: "domain", FULL: "full", LIMITED: "limited" },
    OmidVerificationVendor: {},
    CompanionAdSelectionSettings: Object.assign(class {}, { CreativeType: {}, ResourceType: {}, SizeCriteria: {} }),
    secureSignals: { push: nothing },
    dai: { api: {} },
  };
  window.google = { ...window.google, ima };
})();
