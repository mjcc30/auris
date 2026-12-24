import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { expect, it } from "vitest";

/** The service worker with fake caches; returns its fetch handler. */
function worker(fetchImpl: () => Promise<Response>) {
  const stored = new Map<string, Response>();
  const cache = { put: async (r: Request, a: Response) => { stored.set(r.url, a); } };
  const caches = { open: async () => cache, match: async (r: Request) => stored.get(r.url)?.clone() };
  const on: Record<string, (e: unknown) => void> = {};
  const self = { location: { origin: "http://auris" }, addEventListener: (n: string, f: (e: unknown) => void) => { on[n] = f; } };
  const code = readFileSync(resolve(__dirname, "../public/sw.js"), "utf8");
  new Function("self", "caches", "fetch", code)(self, caches, () => fetchImpl());
  return (url: string) => new Promise<Response>((done) => {
    on.fetch({ request: new Request(url), respondWith: (r: Promise<Response>) => { void r.then(done); }, waitUntil: () => {} });
  });
}

it("the offline copy of the state stays the last one with a queue (#1023)", async () => {
  let answer = async () => Response.json({ queue: ["a"], queue_rev: 7 });
  const get = worker(() => answer());
  await get("http://auris/api/state");
  answer = async () => Response.json({ queue_rev: 7 }, { headers: { "cache-control": "no-store" } });
  expect(await (await get("http://auris/api/state")).json()).toEqual({ queue_rev: 7 });
  answer = async () => { throw new TypeError("offline"); };
  expect(await (await get("http://auris/api/state")).json()).toEqual({ queue: ["a"], queue_rev: 7 });
});
