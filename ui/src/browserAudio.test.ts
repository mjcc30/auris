// #321 — unit tests for the pure WebAudio scheduling helper nextStartTime.
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { BrowserAudio, nextStartTime } from "./browserAudio";

describe("nextStartTime (#321 zen/calm glitches)", () => {
  it("keeps the schedule when the buffer is on time", () => {
    // next is ahead by more than minLead: play as scheduled, no gap
    expect(nextStartTime(10.0, 9.8)).toBe(10.0);
    expect(nextStartTime(10.0, 9.94)).toBe(10.0);
  });

  it("resyncs with the smallest gap when late (no 120 ms hole)", () => {
    // jank of the main thread (zen overlay mount): next is in the past
    expect(nextStartTime(9.0, 10.0)).toBeCloseTo(10.05);
    // just below the min lead
    expect(nextStartTime(10.04, 10.0)).toBeCloseTo(10.05);
  });

  it("refuses a buffer when enough sound is planned, never starts it earlier (#1061)", () => {
    expect(nextStartTime(60.0, 10.0)).toBeNull();
    // boundary: exactly maxLead ahead is kept
    expect(nextStartTime(10.5, 10.0)).toBe(10.5);
  });

  it("respects custom leads", () => {
    expect(nextStartTime(1.0, 2.0, 0.02, 0.3)).toBeCloseTo(2.02);
    expect(nextStartTime(2.4, 2.0, 0.02, 0.3)).toBeNull();
    expect(nextStartTime(2.4, 2.0, 0.02, 0.5)).toBe(2.4);
  });
});

describe("sound planned by BrowserAudio (#1061)", () => {
  interface Piece { at: number; end: number }

  /** Audio clock moved by hand; keeps what each source plays. */
  class FakeClock {
    state = "running";
    currentTime = 0;
    destination = {};
    pieces: Piece[] = [];
    createBuffer(_channels: number, frames: number, rate: number) {
      return { duration: frames / rate, getChannelData: () => new Float32Array(frames) };
    }
    createBufferSource() {
      const ctx = this;
      let piece: Piece;
      return {
        buffer: null as null | { duration: number },
        playbackRate: { value: 1 },
        connect() {},
        start(at: number) {
          piece = { at, end: at + this.buffer!.duration / this.playbackRate.value };
          ctx.pieces.push(piece);
        },
        stop() { piece.end = Math.min(piece.end, Math.max(piece.at, ctx.currentTime)); },
      };
    }
    close() {
      for (const p of this.pieces) p.end = Math.min(p.end, Math.max(p.at, this.currentTime));
      return Promise.resolve();
    }
    heard() { return this.pieces.filter((p) => p.end > p.at).sort((a, b) => a.at - b.at); }
    overlap() {
      const h = this.heard();
      return h.reduce((s, p, i) => s + (i ? Math.max(0, h[i - 1].end - p.at) : 0), 0);
    }
    silence() {
      const h = this.heard();
      return h.reduce((s, p, i) => s + (i ? Math.max(0, p.at - h[i - 1].end) : 0), 0);
    }
    /** Seconds planned after now. */
    lead() { return Math.max(this.currentTime, ...this.heard().map((p) => p.end)) - this.currentTime; }
  }

  const RATE = 1000;
  const PIECE = 0.1;

  function player() {
    const ba = new BrowserAudio();
    const ctx = new FakeClock();
    const inner = ba as unknown as { ctx: FakeClock; running: boolean; onMessage(e: { data: unknown }): void };
    inner.ctx = ctx;
    inner.running = true;
    let rate = RATE;
    const spec = (sample_rate = RATE) => {
      rate = sample_rate;
      inner.onMessage({ data: JSON.stringify({ type: "audio_spec", sample_rate, channels: 1 }) });
    };
    const flush = () => inner.onMessage({ data: '{"type":"audio_flush"}' });
    const pcm = () => inner.onMessage({ data: new Float32Array(rate * PIECE).buffer });
    /** `secs` of a network that gives each piece on time. */
    const steady = (secs: number) => {
      for (let i = 0; i < Math.round(secs / PIECE); i++) { pcm(); ctx.currentTime += PIECE; }
    };
    /** `secs` without network, then everything late at once. */
    const cut = (secs: number) => {
      ctx.currentTime += secs;
      for (let i = 0; i < Math.round(secs / PIECE); i++) pcm();
    };
    spec();
    return { ba, ctx, spec, flush, pcm, steady, cut };
  }

  it("never plays the late sound over the sound already planned", () => {
    for (const secs of [0.6, 2, 3, 7]) {
      const { ctx, steady, cut } = player();
      steady(5); cut(secs); steady(5);
      expect(ctx.overlap(), `${secs} s without network`).toBeCloseTo(0);
    }
  });

  it("stops once for a network that fails for 2 s every 20 s, then has the reserve", () => {
    const { ctx, steady, cut } = player();
    steady(5); cut(2);
    const first = ctx.silence();
    expect(first).toBeGreaterThan(1.5);
    for (let i = 0; i < 4; i++) { steady(18); cut(2); }
    expect(ctx.silence()).toBeCloseTo(first);
    expect(ctx.overlap()).toBeCloseTo(0);
  });

  it("limits the reserve after a long cut", () => {
    const { ctx, steady, cut } = player();
    steady(5); cut(30);
    expect(ctx.lead()).toBeLessThanOrEqual(2.5 + PIECE);
    expect(ctx.lead()).toBeGreaterThan(2.4); // only the sound past the limit is lost
  });

  it("gives the reserve back once the network holds, without a hole", () => {
    const { ctx, steady, cut } = player();
    steady(5); cut(2);
    const silence = ctx.silence();
    expect(ctx.lead()).toBeGreaterThan(1.5);
    steady(400);
    expect(ctx.lead()).toBeLessThanOrEqual(0.5);
    expect(ctx.silence()).toBeCloseTo(silence);
    expect(ctx.overlap()).toBeCloseTo(0);
  });

  it("keeps the delay and the speed on a good network", () => {
    const { ctx, steady } = player();
    steady(120);
    expect(ctx.lead()).toBeLessThan(0.1);
    expect(ctx.silence()).toBeCloseTo(0);
    expect(ctx.pieces.every((p) => Math.abs(p.end - p.at - PIECE) < 1e-6)).toBe(true);
  });

  it("never changes the speed while the delay stays within the usual one", () => {
    const { ctx, pcm, steady } = player();
    for (let i = 0; i < 4; i++) pcm(); // 0.4 s ahead, as after a burst at the start
    steady(120);
    expect(ctx.lead()).toBeGreaterThan(0.3);
    expect(ctx.pieces.every((p) => Math.abs(p.end - p.at - PIECE) < 1e-6)).toBe(true);
  });

  it("silences what is planned on a flush, and the next piece starts at once", () => {
    for (const rate of [undefined, RATE, RATE * 2]) { // seek or resume, then another track
      const { ctx, flush, spec, pcm, steady, cut } = player();
      steady(5); cut(2);
      expect(ctx.lead()).toBeGreaterThan(1.5);
      flush();
      expect(ctx.lead()).toBeCloseTo(0);
      if (rate) spec(rate);
      pcm();
      expect(ctx.overlap()).toBeCloseTo(0);
      expect(ctx.lead()).toBeLessThan(0.2);
    }
  });

  it("keeps the short delay when the server catches up after a pause", () => {
    const { ctx, flush, steady, cut } = player();
    steady(5); cut(2);
    flush();
    cut(8); // the server sends at once the 8 s of the pause
    expect(ctx.lead()).toBeLessThanOrEqual(0.5 + PIECE);
    expect(ctx.overlap()).toBeCloseTo(0);
  });

  it("plays the end of a track, then the next one, at the same rate or another", () => {
    for (const rate of [RATE, RATE * 2]) {
      for (const secs of [0, 2]) { // usual delay, then the reserve left by a cut
        const { ctx, spec, pcm, steady, cut } = player();
        steady(5); cut(secs);
        const silence = ctx.silence();
        const planned = ctx.lead();
        spec(rate);
        expect(ctx.lead()).toBeCloseTo(planned);
        pcm();
        expect(ctx.lead()).toBeCloseTo(planned + PIECE);
        steady(5);
        expect(ctx.overlap()).toBeCloseTo(0);
        expect(ctx.silence()).toBeCloseTo(silence);
      }
    }
  });

  it("loses nothing of the next track when its start comes at once", () => {
    const { ctx, spec, pcm } = player();
    for (let i = 0; i < 4; i++) pcm();
    const planned = ctx.lead();
    spec();
    for (let i = 0; i < 4; i++) pcm();
    expect(ctx.lead()).toBeCloseTo(planned + 4 * PIECE);
    expect(ctx.overlap()).toBeCloseTo(0);
  });

  it("starts the next track with the short delay after a slow opening", () => {
    const { ctx, spec, pcm, steady } = player();
    steady(5);
    ctx.currentTime += 3; // not a network cut
    spec();
    for (let i = 0; i < 20; i++) pcm();
    expect(ctx.lead()).toBeLessThanOrEqual(0.5 + PIECE);
  });

  it("starts without delay after a gesture that came late", () => {
    const { ctx, pcm, steady } = player();
    Object.assign(ctx, { state: "suspended", resume: () => Promise.resolve() });
    for (let i = 0; i < 20; i++) pcm();
    ctx.state = "running";
    steady(1);
    expect(ctx.lead()).toBeLessThan(0.1);
    expect(ctx.overlap()).toBeCloseTo(0);
  });

  it("leaves no planned sound after Stop", () => {
    const { ba, ctx, steady, cut } = player();
    steady(5); cut(2);
    ba.stop();
    expect(ctx.lead()).toBeCloseTo(0);
  });
});

describe("BrowserAudio.unlock (#536 iOS Safari gesture)", () => {
  class FakeAudioContext {
    state = "suspended";
    resumeCalls = 0;
    resume() { this.resumeCalls++; this.state = "running"; return Promise.resolve(); }
  }

  function withFakeAC(fn: (ba: BrowserAudio, ac: FakeAudioContext) => void) {
    const g = globalThis as unknown as { window?: unknown };
    g.window = { AudioContext: FakeAudioContext };
    try {
      const ba = new BrowserAudio();
      ba.unlock();
      const ac = (ba as unknown as { ctx: FakeAudioContext }).ctx;
      fn(ba, ac);
    } finally {
      delete g.window;
    }
  }

  it("creates the AudioContext and resumes it (must be called inside a user gesture)", () => {
    withFakeAC((_ba, ac) => {
      expect(ac).toBeInstanceOf(FakeAudioContext);
      expect(ac.resumeCalls).toBe(1);
      expect(ac.state).toBe("running");
    });
  });

  it("reuses the running context on later unlocks (no extra resume)", () => {
    withFakeAC((ba, ac) => {
      ba.unlock();
      expect((ba as unknown as { ctx: FakeAudioContext }).ctx).toBe(ac);
      expect(ac.resumeCalls).toBe(1);
    });
  });
});

describe("the socket of \"Play here\" after a network cut (#1131)", () => {
  class FakeSocket {
    static all: FakeSocket[] = [];
    binaryType = "";
    closed = false;
    onmessage: ((e: { data: unknown }) => void) | null = null;
    onclose: (() => void) | null = null;
    onerror: (() => void) | null = null;
    constructor() { FakeSocket.all.push(this); }
    close() { this.closed = true; }
  }
  const last = () => FakeSocket.all[FakeSocket.all.length - 1];
  const open = () => FakeSocket.all.filter((s) => !s.closed);
  const sound = () => last().onmessage?.({ data: new Float32Array(0).buffer });

  beforeEach(() => {
    vi.useFakeTimers();
    FakeSocket.all = [];
    vi.stubGlobal("WebSocket", FakeSocket);
    vi.stubGlobal("location", { protocol: "http:", host: "server" });
  });
  afterEach(() => { vi.useRealTimers(); vi.unstubAllGlobals(); });

  it("is opened again once it was lost", () => {
    const ba = new BrowserAudio();
    ba.start();
    last().onclose?.();
    ba.reconnect();
    expect(FakeSocket.all).toHaveLength(2);
  });

  it("is replaced when it brings nothing any more", () => {
    const ba = new BrowserAudio();
    ba.start();
    const old = last();
    sound();
    vi.advanceTimersByTime(3000);
    ba.reconnect();
    expect(FakeSocket.all).toHaveLength(2);
    expect(old.closed).toBe(true);
    expect(open()).toHaveLength(1);
  });

  it("is kept while it brings sound", () => {
    const ba = new BrowserAudio();
    ba.start();
    sound();
    vi.advanceTimersByTime(200);
    ba.reconnect();
    expect(FakeSocket.all).toHaveLength(1);
  });

  it("stays the only one when the old one closes late", () => {
    const ba = new BrowserAudio();
    ba.start();
    const old = last();
    ba.stop();
    ba.start();
    old.onclose?.();
    ba.start();
    expect(open()).toHaveLength(1);
  });

  it("is not opened when this browser does not play", () => {
    const ba = new BrowserAudio();
    ba.reconnect();
    ba.start();
    ba.stop();
    ba.reconnect();
    expect(FakeSocket.all).toHaveLength(1);
  });
});
