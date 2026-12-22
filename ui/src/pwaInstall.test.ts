import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { homeScreenPlatform, installLine, runsInstalled } from "./pwaInstall";

// #898 — who is offered the app on the home screen, and the kept install prompt.

const UA = {
  iphone: "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1",
  ipad: "Mozilla/5.0 (iPad; CPU OS 12_5 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/12.1 Mobile/15E148 Safari/604.1",
  mac: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15",
  android: "Mozilla/5.0 (Linux; Android 15; Pixel 9) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Mobile Safari/537.36",
  windows: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36",
};

describe("homeScreenPlatform (#898)", () => {
  const at = (userAgent: string, platform = "", maxTouchPoints = 0, coarsePointer = false) =>
    homeScreenPlatform({ userAgent, platform, maxTouchPoints, coarsePointer });

  it("recognises iPhone and iPad", () => {
    expect(at(UA.iphone, "iPhone", 5, true)).toBe("ios");
    expect(at(UA.ipad, "iPad", 5, true)).toBe("ios");
  });

  it("recognises iPadOS, which reports a Mac with touch points", () => {
    expect(at(UA.mac, "MacIntel", 5, true)).toBe("ios");
    expect(at(UA.mac, "MacIntel", 0)).toBeNull();
    expect(at(UA.mac, "MacIntel", 1)).toBeNull();
  });

  it("recognises Android only with a coarse pointer", () => {
    expect(at(UA.android, "Linux armv81", 5, true)).toBe("android");
    expect(at(UA.android, "Linux armv81", 0, false)).toBeNull();
  });

  it("offers nothing to a computer, even with a touch screen", () => {
    expect(at(UA.windows, "Win32", 0)).toBeNull();
    expect(at(UA.windows, "Win32", 10, true)).toBeNull();
  });
});

describe("runsInstalled (#898)", () => {
  const media = (mode: string) => (q: string) => q === `(display-mode: ${mode})`;

  it.each(["standalone", "fullscreen", "minimal-ui"])("is true in display-mode %s", (mode) => {
    expect(runsInstalled(media(mode))).toBe(true);
  });

  it("is true for an iOS home-screen app, false in a browser tab", () => {
    expect(runsInstalled(media("browser"), true)).toBe(true);
    expect(runsInstalled(media("browser"), false)).toBe(false);
    expect(runsInstalled(media("browser"))).toBe(false);
  });
});

describe("installLine (#898)", () => {
  const base = { platform: "android" as const, installed: false, ready: true, dismissed: false };

  it("shows on Android once the browser gave its prompt, on iOS right away", () => {
    expect(installLine(base)).toBe("android");
    expect(installLine({ ...base, ready: false })).toBeNull();
    expect(installLine({ ...base, platform: "ios", ready: false })).toBe("ios");
  });

  it("never shows on a computer, once installed or once closed", () => {
    expect(installLine({ ...base, platform: null })).toBeNull();
    expect(installLine({ ...base, installed: true })).toBeNull();
    expect(installLine({ ...base, dismissed: true })).toBeNull();
    expect(installLine({ ...base, platform: "ios", dismissed: true })).toBeNull();
  });
});

describe("kept prompt and dismissal (#898)", () => {
  let win: EventTarget;
  let store: Map<string, string>;

  // The listener is registered when the module is evaluated: load a fresh copy.
  const load = async () => {
    vi.resetModules();
    return import("./pwaInstall");
  };
  const offer = (outcome: "accepted" | "dismissed" = "accepted") => {
    const prompt = vi.fn(async () => {});
    const e = Object.assign(new Event("beforeinstallprompt", { cancelable: true }), { prompt, userChoice: Promise.resolve({ outcome }) });
    win.dispatchEvent(e);
    return { e, prompt };
  };

  beforeEach(() => {
    win = new EventTarget();
    store = new Map();
    vi.stubGlobal("window", win);
    vi.stubGlobal("localStorage", {
      getItem: (k: string) => store.get(k) ?? null,
      setItem: (k: string, v: string) => { store.set(k, v); },
      removeItem: (k: string) => { store.delete(k); },
    });
  });
  afterEach(() => vi.unstubAllGlobals());

  it("keeps an event fired before anything subscribes, without the browser's own bar", async () => {
    const m = await load();
    const { e } = offer();
    expect(e.defaultPrevented).toBe(true);
    expect(m.installReady()).toBe(true);
  });

  it("uses the prompt once and tells subscribers", async () => {
    const m = await load();
    const seen = vi.fn();
    const stop = m.subscribeInstall(seen);
    const { prompt } = offer();
    expect(seen).toHaveBeenCalledTimes(1);
    m.promptInstall();
    m.promptInstall();
    expect(prompt).toHaveBeenCalledTimes(1);
    expect(m.installReady()).toBe(false);
    expect(seen).toHaveBeenCalledTimes(2);
    stop();
    offer();
    expect(seen).toHaveBeenCalledTimes(2);
  });

  it("drops the prompt once the app is installed", async () => {
    const m = await load();
    offer();
    win.dispatchEvent(new Event("appinstalled"));
    expect(m.installReady()).toBe(false);
  });

  it("remembers the dismissal on the next visit until it is offered again", async () => {
    let m = await load();
    expect(m.installDismissed()).toBe(false);
    m.dismissInstall();
    expect(m.installDismissed()).toBe(true);
    m = await load();
    expect(m.installDismissed()).toBe(true);
    m.offerInstallAgain();
    expect(m.installDismissed()).toBe(false);
    m = await load();
    expect(m.installDismissed()).toBe(false);
  });

  it("still closes for this visit when storage is blocked", async () => {
    const blocked = () => { throw new Error("blocked"); };
    vi.stubGlobal("localStorage", { getItem: blocked, setItem: blocked, removeItem: blocked });
    const m = await load();
    expect(m.installDismissed()).toBe(false);
    m.dismissInstall();
    expect(m.installDismissed()).toBe(true);
    m.offerInstallAgain();
    expect(m.installDismissed()).toBe(false);
  });
});
