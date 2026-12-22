// PWA install offer (#95, #898): which phone can add Auris to its home screen,
// the browser's install prompt kept until it is used, and the closed line.

/** `beforeinstallprompt` event (Chromium only), missing from the TS DOM library. */
interface BeforeInstallPromptEvent extends Event {
  prompt(): Promise<unknown>;
}

export type HomeScreenPlatform = "ios" | "android" | null;

interface BrowserEnv {
  userAgent: string;
  platform: string;
  maxTouchPoints: number;
  coarsePointer: boolean;
}

const matches = (query: string) => window.matchMedia(query).matches;

const browserEnv = (): BrowserEnv => ({
  userAgent: navigator.userAgent,
  platform: navigator.platform,
  maxTouchPoints: navigator.maxTouchPoints,
  coarsePointer: matches("(pointer: coarse)"),
});

/** Phone or tablet with a home screen, null on a computer. iPadOS reports a Mac with touch points. */
export function homeScreenPlatform(env: BrowserEnv = browserEnv()): HomeScreenPlatform {
  if (/iPhone|iPad|iPod/.test(env.userAgent)) return "ios";
  if (env.platform === "MacIntel" && env.maxTouchPoints > 1) return "ios";
  return /Android/.test(env.userAgent) && env.coarsePointer ? "android" : null;
}

/** Whether the page already runs as an installed app (`navigator.standalone`: iOS only). */
export function runsInstalled(
  media: (query: string) => boolean = matches,
  iosStandalone = (navigator as Navigator & { standalone?: boolean }).standalone,
): boolean {
  return iosStandalone === true
    || ["standalone", "fullscreen", "minimal-ui"].some((mode) => media(`(display-mode: ${mode})`));
}

/** Which line to show: Android needs the browser's prompt, iOS has none and gets instructions. */
export function installLine({ platform, installed, ready, dismissed }: {
  platform: HomeScreenPlatform; installed: boolean; ready: boolean; dismissed: boolean;
}): HomeScreenPlatform {
  if (installed || dismissed) return null;
  return platform === "android" && !ready ? null : platform;
}

const DISMISS_KEY = "auris:install-dismissed";

let kept: BeforeInstallPromptEvent | null = null;
let dismissed = false;
try { dismissed = localStorage.getItem(DISMISS_KEY) === "1"; } catch { /* storage unavailable */ }

const listeners = new Set<() => void>();
const emit = () => listeners.forEach((fn) => fn());

export function subscribeInstall(fn: () => void): () => void {
  listeners.add(fn);
  return () => { listeners.delete(fn); };
}

export const installReady = () => kept !== null;
export const installDismissed = () => dismissed;

/** Opens the browser's install dialog. An event can be used only once. */
export function promptInstall(): void {
  const event = kept;
  if (!event) return;
  kept = null;
  emit();
  event.prompt().catch(() => { /* refused by the browser */ });
}

export function dismissInstall(): void {
  dismissed = true;
  try { localStorage.setItem(DISMISS_KEY, "1"); } catch { /* closed for this visit only */ }
  emit();
}

export function offerInstallAgain(): void {
  dismissed = false;
  try { localStorage.removeItem(DISMISS_KEY); } catch { /* storage unavailable */ }
  emit();
}

// Registered at module load: the event can fire before React mounts.
if (typeof window !== "undefined") {
  window.addEventListener("beforeinstallprompt", (e) => {
    e.preventDefault(); // no second offer from the browser's own bar
    kept = e as BeforeInstallPromptEvent;
    emit();
  });
  window.addEventListener("appinstalled", () => { kept = null; emit(); });
}
