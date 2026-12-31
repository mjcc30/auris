// #1131: one /ws link, opened again by itself after a cut.
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { api } from "./api";
import { restartAsked } from "./apiHttp";
import { LOST_AFTER_MS, OPEN_TIMEOUT_MAX_MS, OPEN_TIMEOUT_MS, RETRY_FIRST_MS, RETRY_MAX_MS, ServerLink, readServerMessage } from "./serverConnection";

class FakeSocket {
  static all: FakeSocket[] = [];
  onopen: (() => void) | null = null;
  onmessage: ((e: { data: string }) => void) | null = null;
  onclose: (() => void) | null = null;
  closed = false;
  constructor(readonly url: string) { FakeSocket.all.push(this); }
  close() { this.closed = true; }
  /** The handshake is done: the message may still be on its way. */
  accept() { this.onopen?.(); }
  /** The server answers. */
  say(data = "hello") { this.onmessage?.({ data }); }
  /** The network drops it. */
  drop() { this.closed = true; this.onclose?.(); }
}

const sockets = () => FakeSocket.all;
const last = () => FakeSocket.all[FakeSocket.all.length - 1];
const open = () => FakeSocket.all.filter((s) => !s.closed);
const wait = (ms: number) => vi.advanceTimersByTimeAsync(ms);

let rev = 0;
let messages: string[];
let backs: number;
let shown: boolean[];
let link: ServerLink;

beforeEach(() => {
  vi.useFakeTimers();
  vi.stubGlobal("WebSocket", FakeSocket);
  FakeSocket.all = [];
  rev = 0;
  messages = [];
  backs = 0;
  shown = [];
  link = new ServerLink({
    url: () => `ws://server/ws?queue_rev=${rev}`,
    onMessage: (d) => messages.push(d),
    onBack: () => { backs++; },
    onLost: (l) => shown.push(l),
  });
});

afterEach(() => {
  link.stop();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

/** A link the server has answered. */
function connected() {
  link.start();
  last().say();
}

describe("ServerLink (#1131)", () => {
  it("opens one socket and gives its messages in order", () => {
    connected();
    last().say("second");
    expect(sockets()).toHaveLength(1);
    expect(messages).toEqual(["hello", "second"]);
    expect(backs).toBe(0); // the page reads the state itself when it starts
  });

  it("opens again after a short wait, with the queue held now", async () => {
    connected();
    rev = 42;
    last().drop();
    await wait(499);
    expect(sockets()).toHaveLength(1);
    await wait(1);
    expect(sockets()).toHaveLength(2);
    expect(last().url).toBe("ws://server/ws?queue_rev=42");
    last().say();
    expect(backs).toBe(1);
    expect(shown).toEqual([]);
  });

  it("waits longer each time, up to a limit", async () => {
    connected();
    last().drop();
    const waits: number[] = [];
    for (let i = 0; i < 5; i++) {
      const count = sockets().length;
      let ms = 0;
      while (sockets().length === count) { await wait(100); ms += 100; }
      waits.push(ms);
      last().drop();
    }
    expect(waits).toEqual([500, 1000, RETRY_MAX_MS, RETRY_MAX_MS, RETRY_MAX_MS]);
  });

  it("starts again from the short wait after the server answered", async () => {
    connected();
    last().drop();
    await wait(500);
    last().drop();
    await wait(1000);
    last().say();
    last().drop();
    await wait(500);
    expect(sockets()).toHaveLength(4);
  });

  it("says the server is lost only after several seconds without it", async () => {
    connected();
    last().drop();
    for (let ms = 0; ms < LOST_AFTER_MS - 100; ms += 100) {
      await wait(100);
      if (!last().closed) last().drop();
    }
    expect(shown).toEqual([]);
    await wait(200);
    expect(shown).toEqual([true]);
    last().drop();
    await wait(RETRY_MAX_MS);
    last().say();
    expect(shown).toEqual([true, false]);
    expect(backs).toBe(1);
  });

  it("gives up a socket that never answers and opens another", async () => {
    connected();
    last().drop();
    await wait(500);
    const hung = last();
    await wait(OPEN_TIMEOUT_MS + 1000);
    expect(hung.closed).toBe(true);
    expect(sockets().length).toBeGreaterThan(2);
    expect(open()).toHaveLength(1);
  });

  it("waits long enough for a first message that is slow to arrive", async () => {
    connected();
    // every new socket answers after 8 s: a long queue on a slow link
    vi.stubGlobal("WebSocket", class extends FakeSocket {
      private opening = setTimeout(() => this.accept(), 100);
      private answer = setTimeout(() => this.say("queue"), 8000);
      close() { clearTimeout(this.opening); clearTimeout(this.answer); super.close(); }
    });
    last().drop();
    await wait(30_000);
    expect(messages).toEqual(["hello", "queue"]);
    expect(shown).toEqual([true, false]);
  });

  it("does not cover the first load while its message is still arriving", async () => {
    link.start();
    await wait(100);
    last().accept();
    await wait(7900);
    expect(sockets()).toHaveLength(1);
    expect(shown).toEqual([]);
    last().say("queue");
    expect(messages).toEqual(["queue"]);
    await wait(OPEN_TIMEOUT_MAX_MS);
    expect(sockets()).toHaveLength(1);
    expect(shown).toEqual([]);
  });

  it("gives up a first socket that opened and stays silent", async () => {
    link.start();
    const first = last();
    first.accept();
    await wait(OPEN_TIMEOUT_MAX_MS - 1);
    expect(first.closed).toBe(false);
    await wait(1);
    expect(first.closed).toBe(true);
    await wait(RETRY_FIRST_MS);
    expect(sockets()).toHaveLength(2);
    await wait(LOST_AFTER_MS);
    expect(shown).toEqual([true]);
  });

  it("says the server is lost when the first socket opens and closes at once", async () => {
    link.start();
    // a proxy that accepts, then closes: no server behind it
    for (let ms = 0; ms < LOST_AFTER_MS; ms += 100) {
      if (!last().closed) { last().accept(); last().drop(); }
      await wait(100);
    }
    expect(shown).toEqual([true]);
  });

  it("after a failure, an open socket without a message still counts as away", async () => {
    link.start();
    last().drop();
    await wait(RETRY_FIRST_MS);
    last().accept();
    await wait(LOST_AFTER_MS);
    expect(shown).toEqual([true]);
  });

  /** How long the socket just made is kept, opened or still connecting. */
  async function kept(opens = true) {
    const socket = last();
    if (opens) socket.accept();
    let ms = 0;
    while (!socket.closed) { await wait(500); ms += 500; }
    while (last() === socket) await wait(100);
    return ms;
  }

  it("gives a silent socket twice as long each time, up to a limit, until an answer", async () => {
    link.start();
    last().drop();
    await wait(RETRY_FIRST_MS);
    const times: number[] = [];
    for (let i = 0; i < 6; i++) times.push(await kept());
    const max = OPEN_TIMEOUT_MAX_MS;
    expect(times).toEqual([OPEN_TIMEOUT_MS, 10_000, 20_000, 40_000, max, max]);
    last().say();
    last().drop();
    await wait(RETRY_FIRST_MS);
    expect(await kept()).toBe(OPEN_TIMEOUT_MS);
  });

  it("does not wait longer for a socket that never opened", async () => {
    link.start();
    const times: number[] = [];
    // a device that is starting again: the connection hangs
    for (let i = 0; i < 4; i++) times.push(await kept(false));
    expect(times).toEqual(Array(4).fill(OPEN_TIMEOUT_MS));
  });

  it("no longer listens to a socket it gave up", async () => {
    connected();
    const old = last();
    old.drop();
    await wait(500);
    // what the browser would still deliver goes to these
    expect(old.onopen).toBeNull();
    expect(old.onmessage).toBeNull();
    expect(old.onclose).toBeNull();
    old.say("late");
    last().say();
    expect(messages).toEqual(["hello", "hello"]);
    expect(sockets()).toHaveLength(2);
  });

  it("tries at once when the network is back, with one socket at a time", () => {
    connected();
    const old = last();
    link.retry();
    expect(sockets()).toHaveLength(2);
    expect(old.closed).toBe(true);
    expect(open()).toHaveLength(1);
    last().say();
    expect(backs).toBe(1);
    expect(shown).toEqual([]);
  });

  it("does not count the time the page is hidden", async () => {
    connected();
    link.setHidden(true);
    last().drop();
    for (let i = 0; i < 20; i++) { await wait(1000); if (!last().closed) last().drop(); }
    expect(shown).toEqual([]);
    const count = sockets().length;
    link.setHidden(false);
    expect(sockets()).toHaveLength(count + 1); // at once
    last().say();
    expect(shown).toEqual([]);
  });

  it("counts from the return of the page when the server is still away", async () => {
    connected();
    last().drop();
    await wait(LOST_AFTER_MS - 1000);
    link.setHidden(true);
    await wait(60_000);
    link.setHidden(false);
    await wait(LOST_AFTER_MS - 100);
    expect(shown).toEqual([]);
    await wait(100);
    expect(shown).toEqual([true]);
  });

  it("leaves no socket and no timer once stopped", async () => {
    connected();
    last().drop();
    link.stop();
    await wait(60_000);
    link.retry();
    link.setHidden(false);
    expect(sockets()).toHaveLength(1);
    expect(vi.getTimerCount()).toBe(0);
    link.start();
    link.stop();
    expect(open()).toHaveLength(0);
    expect(vi.getTimerCount()).toBe(0);
    expect(shown).toEqual([]);
  });

  it("is stale only between a lost socket and the next answer", async () => {
    link.start();
    expect(link.stale).toBe(false); // never answered: the offline copy is all there is
    last().say();
    expect(link.stale).toBe(false);
    last().drop();
    expect(link.stale).toBe(true);
    await wait(500);
    last().say();
    expect(link.stale).toBe(false);
  });

  it("reads the state again when the server answers for the first time after a failure", async () => {
    link.start();
    last().drop();
    await wait(500);
    last().say();
    expect(backs).toBe(1);
  });
});

describe("restart asked from the page (#380, #1131)", () => {
  it("says at once that the server is away", async () => {
    connected();
    await restartAsked(Promise.resolve({ ok: true }));
    last().drop();
    expect(shown).toEqual([true]);
    await wait(500);
    last().say();
    expect(shown).toEqual([true, false]);
    // one restart, one window: the next cut is an ordinary one
    last().drop();
    expect(shown).toEqual([true, false]);
  });

  it("also when the server closed before it answered the request", async () => {
    connected();
    const call = restartAsked(Promise.reject(new TypeError("Failed to fetch")));
    await expect(call).rejects.toThrow("Failed to fetch");
    last().drop();
    expect(shown).toEqual([true]);
  });

  it("is announced by the two requests of the page that restart it", async () => {
    vi.stubGlobal("fetch", async () => new Response(JSON.stringify({ ok: true, message: "" })));
    for (const ask of [api.updateRestart, api.reboot]) {
      shown = [];
      connected();
      await ask();
      last().drop();
      expect(shown).toEqual([true]);
      await wait(500);
      last().say();
      link.stop();
    }
  });

  it("not when the server refused", async () => {
    connected();
    await restartAsked(Promise.resolve({ ok: false }));
    last().drop();
    await expect(restartAsked(Promise.reject(Object.assign(new Error("403"), { status: 403 })))).rejects.toThrow("403");
    last().drop();
    expect(shown).toEqual([]);
  });

  it("not long after a restart that never came", async () => {
    connected();
    await restartAsked(Promise.resolve({ ok: true }));
    await wait(60_000);
    last().drop();
    expect(shown).toEqual([]);
  });
});

describe("readServerMessage (#904, #1023)", () => {
  function fake(known = true) {
    const calls: string[] = [];
    const to = {
      state: () => { calls.push("state"); return known; },
      read: () => { calls.push("read"); },
      refresh: () => { calls.push("refresh"); },
      say: (m: string, kind?: string) => { calls.push(`say ${m} ${kind ?? "-"}`); },
    };
    return { calls, read: (data: unknown) => readServerMessage(typeof data === "string" ? data : JSON.stringify(data), to) };
  }

  it("applies a state without asking anything", () => {
    const { calls, read } = fake();
    read({ type: "state", payload: {} });
    read({ status: "playing" }); // a state sent bare
    expect(calls).toEqual(["state", "state"]);
  });

  it("reads the state when the queue of an event was lost", () => {
    const { calls, read } = fake(false);
    read({ type: "state", payload: {} });
    expect(calls).toEqual(["state", "read"]);
  });

  it("shows the message of the engine and reads everything again", () => {
    const { calls, read } = fake();
    read({ type: "error", payload: { message: "no stream" } });
    read({ type: "alarm", payload: { message: "wake up" } });
    expect(calls).toEqual(["say no stream error", "refresh", "say wake up -", "refresh"]);
  });

  it("reads everything again on another event or a broken message", () => {
    const { calls, read } = fake();
    read({ type: "queue" });
    read("{");
    expect(calls).toEqual(["refresh", "refresh"]);
  });
});
