// Requests to the server: fetch, errors, bodies. Taken out of api.ts (#1023).

import { demoFetch, isDemo } from "./demo";
import { clearCache } from "./pageCache";

/** Real fetch, or answers replayed from the demo manifest in a VITE_DEMO=1 build (#480). */
export async function http(path: string, init?: RequestInit): Promise<Response> {
  return isDemo() ? demoFetch(path, init) : fetch(path, init);
}

export async function errMsg(r: Response): Promise<string> {
  let msg = `HTTP ${r.status}`;
  try {
    const j = await r.json();
    if (j.error) msg = j.error;
  } catch { /* keep the status */ }
  return msg;
}

async function accepted(path: string, init?: RequestInit): Promise<Response> {
  const r = await http(path, init);
  if (r.status === 401 && !path.startsWith("/api/auth/")) {
    // access token required (#97): the app shows the login screen, and keeps nothing of the last user
    clearCache();
    window.dispatchEvent(new CustomEvent("auris:unauthorized"));
  }
  if (!r.ok) throw Object.assign(new Error(await errMsg(r)), { status: r.status });
  return r;
}

/** Player command: its answer is the whole state, queue included, and nobody reads it, so
 * the download stops there (#1023). The change comes by the WebSocket and the next read. */
export async function command(path: string, init: RequestInit): Promise<void> {
  const r = await accepted(path, init);
  r.body?.cancel().catch(() => { /* already received */ });
}

export async function req<T>(path: string, init?: RequestInit): Promise<T> {
  const r = await accepted(path, init);
  if (r.status === 204) return null as T;
  const txt = await r.text();
  return (txt ? JSON.parse(txt) : null) as T;
}

/** A restart asked from the page closes the /ws socket within this time. */
const RESTART_WITHIN_MS = 30_000;
let restartUntil = 0;

/** Wraps a request that restarts the server: the page then says so as soon as it goes (#380, #1131). */
export function restartAsked<T>(call: Promise<T>): Promise<T> {
  restartUntil = Date.now() + RESTART_WITHIN_MS;
  return call.then(
    (r) => {
      if ((r as { ok?: boolean } | null)?.ok === false) restartUntil = 0;
      return r;
    },
    (e: { status?: number }) => {
      // refused; no status: the server went before it answered
      if (e?.status) restartUntil = 0;
      throw e;
    },
  );
}

/** Whether a socket closed now is that restart. True once. */
export function takeRestartAsked(): boolean {
  const asked = restartUntil > Date.now();
  restartUntil = 0;
  return asked;
}

export function post(body: unknown): RequestInit {
  return {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(body),
  };
}

export function postText(body: string, contentType: string): RequestInit {
  return { method: "POST", headers: { "Content-Type": contentType }, body };
}

export function patchReq(body: unknown): RequestInit {
  return {
    method: "PATCH",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(body),
  };
}

export function del(): RequestInit {
  return { method: "DELETE" };
}

export function put(body: unknown): RequestInit {
  return {
    method: "PUT",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(body),
  };
}
