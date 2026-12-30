import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { expect, it } from "vitest";

const URL_ = "http://auris/share/abc/stream";
const FILE = "abcdef";

/** The service worker with a fake share stream that answers ranges like the server, and a
 *  cache that, like the real one, refuses a 206. */
function worker(total = FILE.length) {
  const stored = new Map<string, Response>();
  const key = (r: Request | string) => (typeof r === "string" ? r : r.url);
  const cache = {
    put: async (r: Request | string, a: Response) => {
      if (a.status === 206) throw new TypeError("Partial response (status code 206) is unsupported");
      stored.set(key(r), new Response(await a.arrayBuffer(), a));
    },
    match: async (r: Request | string) => stored.get(key(r))?.clone(),
    keys: async () => [...stored.keys()],
    delete: async (k: string) => stored.delete(k),
  };
  const net = { online: true, asked: 0 };
  const fetch = async (r: Request) => {
    if (!net.online) throw new TypeError("offline");
    net.asked++;
    const from = Number(/^bytes=(\d+)-$/.exec(r.headers.get("range") || "")?.[1] ?? 0);
    return new Response(FILE.slice(from), {
      status: 206,
      headers: { "content-range": `bytes ${from}-${total - 1}/${total}`, "content-length": String(total - from), "content-type": "audio/mpeg" },
    });
  };
  const on: Record<string, (e: unknown) => void> = {};
  const self = { location: { origin: "http://auris" }, addEventListener: (n: string, f: (e: unknown) => void) => { on[n] = f; } };
  const code = readFileSync(resolve(__dirname, "../public/sw.js"), "utf8");
  new Function("self", "caches", "fetch", code)(self, { open: async () => cache, match: cache.match }, fetch);
  /** A media element asks for a range; resolves once the worker has no more work. */
  const play = async (range = "bytes=0-") => {
    const pending: Promise<unknown>[] = [];
    const answer = await new Promise<Response>((done, fail) => {
      on.fetch({
        request: new Request(URL_, { headers: { range } }),
        respondWith: (r: Promise<Response>) => { r.then(done, fail); },
        waitUntil: (p: Promise<unknown>) => { pending.push(p); },
      });
    });
    await Promise.all(pending);
    return answer;
  };
  return { play, stored, net };
}

it("a range over the whole file is kept for offline replay, without a second download (#1066)", async () => {
  const { play, stored, net } = worker();
  const answer = await play();
  expect(answer.status).toBe(206);
  expect(await answer.text()).toBe(FILE);
  expect(stored.get(URL_)?.status).toBe(200);
  expect(stored.get(URL_)?.headers.get("content-range")).toBeNull();
  expect(stored.get(URL_)?.headers.get("content-type")).toBe("audio/mpeg");
  expect(net.asked).toBe(1);
  net.online = false;
  expect(await (await play()).text()).toBe(FILE);
});

it("offline, a range of the kept track gets that part, not a 200 (#1066)", async () => {
  const { play, net } = worker();
  await play();
  net.online = false;
  const part = await play("bytes=4-");
  expect(part.status).toBe(206);
  expect(part.headers.get("content-range")).toBe("bytes 4-5/6");
  expect(part.headers.get("content-length")).toBe("2");
  expect(part.headers.get("content-type")).toBe("audio/mpeg");
  expect(await part.text()).toBe("ef");
  expect(await (await play("bytes=1-2")).text()).toBe("bc");
  expect((await play("bytes=6-")).status).toBe(416);
});

it("a part of a file is not kept and evicts nothing (#1066)", async () => {
  const { play, stored } = worker();
  for (let i = 0; i < 30; i++) stored.set(`http://auris/share/old/stream/${i}`, new Response("x"));
  expect((await play("bytes=3-")).status).toBe(206);
  expect(stored.size).toBe(30);
  expect(stored.has(URL_)).toBe(false);
});

it("replaying a kept track evicts no other one (#1066)", async () => {
  const { play, stored } = worker();
  for (let i = 0; i < 29; i++) stored.set(`http://auris/share/old/stream/${i}`, new Response("x"));
  await play();
  await play();
  expect(stored.size).toBe(30);
});

it("a shared track over the size limit is not kept (#1066)", async () => {
  const { play, stored } = worker(64 * 1024 * 1024 + 1);
  await play();
  expect(stored.size).toBe(0);
});
