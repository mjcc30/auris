// This browser tab as an Auris device (#668): a per-tab id kept across
// reloads and a readable name, sent on /ws so other devices can list it.

/** Readable device name from a user agent: "Safari · iPad", "Chrome · Windows". */
export function deviceName(ua: string): string {
  const browser = /Edg\//.test(ua) ? "Edge"
    : /Firefox\/|FxiOS/.test(ua) ? "Firefox"
    : /Chrome\/|CriOS/.test(ua) ? "Chrome"
    : /Safari\//.test(ua) ? "Safari" : null;
  const os = /iPad/.test(ua) ? "iPad"
    : /iPhone/.test(ua) ? "iPhone"
    : /Android/.test(ua) ? "Android"
    : /Windows/.test(ua) ? "Windows"
    : /Mac OS X|Macintosh/.test(ua) ? "macOS"
    : /Linux|X11/.test(ua) ? "Linux" : null;
  return browser && os ? `${browser} · ${os}` : browser ?? os ?? "Navigateur";
}

/** WebSocket URL carrying this device's id and name. */
export function withDevice(url: string, id = clientId(), name = deviceName(navigator.userAgent)): string {
  return `${url}?client=${encodeURIComponent(id)}&name=${encodeURIComponent(name)}`;
}

let memo: string | null = null;

/** Id of this tab, kept across reloads (sessionStorage: each tab is a device). */
export function clientId(): string {
  if (memo) return memo;
  const key = "auris.device";
  try { memo = sessionStorage.getItem(key); } catch { /* no storage: private mode, tests */ }
  if (!memo) {
    // getRandomValues works over plain http on the LAN, randomUUID does not.
    memo = Array.from(crypto.getRandomValues(new Uint8Array(12)), (b) => b.toString(16).padStart(2, "0")).join("");
    try { sessionStorage.setItem(key, memo); } catch { /* the id then lasts until a reload */ }
  }
  return memo;
}
