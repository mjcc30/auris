// #321 — unit tests for the pure WebAudio scheduling helper nextStartTime.
import { describe, expect, it, vi } from "vitest";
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
    return { ba, ctx, spec, pcm, steady, cut };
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

  it("drops the planned sound of the previous track on Next or a new sample rate", () => {
    for (const rate of [RATE, RATE * 2]) {
      const { ctx, spec, pcm, steady, cut } = player();
      steady(5); cut(2);
      spec(rate);
      expect(ctx.lead()).toBeCloseTo(0);
      pcm();
      expect(ctx.overlap()).toBeCloseTo(0);
      expect(ctx.lead()).toBeLessThan(0.2);
    }
  });

  it("drops the planned sound on Pause, and keeps the short delay when the server catches up on Resume", () => {
    const { ba, ctx, steady, cut } = player();
    const mediaSession = { playbackState: "playing" };
    vi.stubGlobal("navigator", { mediaSession });
    const check = () => (ba as unknown as { checkPlaying(): void }).checkPlaying();
    try {
      steady(5); cut(2); check();
      expect(ctx.lead()).toBeGreaterThan(1.5);
      mediaSession.playbackState = "paused";
      check();
      expect(ctx.lead()).toBeCloseTo(0);
      cut(8); // the server sends at once the 8 s of the pause
      expect(ctx.lead()).toBeLessThanOrEqual(0.5 + PIECE);
      expect(ctx.overlap()).toBeCloseTo(0);
    } finally {
      vi.unstubAllGlobals();
    }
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

  /** A started player, and the media session App.tsx writes the position to. */
  function listening() {
    const p = player();
    const given: number[] = [];
    const setPositionState = (s: { position: number }) => { given.push(s.position); };
    const mediaSession = { playbackState: "playing", metadata: { title: "A", album: "" }, setPositionState };
    vi.stubGlobal("navigator", { userAgent: "", mediaSession });
    vi.stubGlobal("location", { protocol: "http:", host: "127.0.0.1" });
    vi.stubGlobal("WebSocket", class { close() {} });
    vi.useFakeTimers({ toFake: ["performance", "setInterval", "clearInterval"] });
    p.ba.start();
    const position = (position: number, duration = 600) => mediaSession.setPositionState({ duration, position } as never);
    /** One second of playback, then the new position. */
    const second = (at: number) => { p.steady(1); vi.advanceTimersByTime(1000); position(at); };
    const done = () => { p.ba.stop(); vi.useRealTimers(); vi.unstubAllGlobals(); };
    return { ...p, mediaSession, setPositionState, given, position, second, done };
  }

  it("drops the planned sound on a seek, forward or back", () => {
    for (const to of [300, 3]) {
      const { ctx, given, position, second, cut, done } = listening();
      try {
        second(100); second(101); cut(2);
        position(102);
        expect(ctx.lead()).toBeGreaterThan(1.5);
        position(to);
        expect(ctx.lead(), `seek to ${to}`).toBeCloseTo(0);
        expect(given).toEqual([100, 101, 102, to]); // the session still gets every position
      } finally {
        done();
      }
    }
  });

  it("keeps the planned sound while the position only follows playback", () => {
    const { ctx, position, second, steady, cut, mediaSession, done } = listening();
    try {
      second(100); cut(2);
      // the states held by the network, all at once after it
      vi.advanceTimersByTime(2000);
      position(101); position(102); position(103);
      steady(1); vi.advanceTimersByTime(9000); position(104); // a page too busy to report them
      // the next track of a gapless transition: the end of this one is still to be heard
      mediaSession.metadata = { title: "B", album: "" };
      position(0);
      position(0.5, 200);
      expect(ctx.lead()).toBeGreaterThan(1.5);
    } finally {
      done();
    }
  });

  describe("end of a track", () => {
    const LEAD = 0.45; // 4 pieces, 50 ms after the first one came
    const DURATION = 100;

    /** Plays until `at` of a 100 s track, with the usual sound planned ahead. */
    function playedTo(at: number) {
      const l = listening();
      for (let i = 0; i < 4; i++) l.pcm();
      l.position(at - 1, DURATION);
      l.steady(1); vi.advanceTimersByTime(1000); l.position(at, DURATION);
      expect(l.ctx.lead()).toBeCloseTo(LEAD);
      const status = (playbackState: string) => {
        l.mediaSession.playbackState = playbackState;
        vi.advanceTimersByTime(100);
      };
      const nextTrack = () => {
        l.mediaSession.metadata = { title: "B", album: "" };
        l.position(0, 200);
      };
      return { ...l, status, nextTrack };
    }

    it("plays the end of the last track of the queue", () => {
      const { ctx, status, done } = playedTo(99.6);
      try {
        status("none");
        expect(ctx.lead()).toBeCloseTo(LEAD);
      } finally { done(); }
    });

    it("plays the end of a track, then the next one, whichever message comes first", () => {
      for (const stateFirst of [true, false]) {
        for (const rate of [RATE, RATE * 2]) {
          const { ctx, spec, steady, nextTrack, done } = playedTo(99.6);
          try {
            const planned = ctx.lead();
            if (stateFirst) nextTrack();
            spec(rate);
            if (!stateFirst) nextTrack();
            expect(ctx.lead()).toBeCloseTo(planned);
            steady(5);
            expect(ctx.overlap()).toBeCloseTo(0);
            expect(ctx.silence()).toBeCloseTo(0);
          } finally { done(); }
        }
      }
    });

    it("loses nothing of the next track when its start comes at once", () => {
      const { ctx, spec, pcm, nextTrack, done } = playedTo(99.6);
      try {
        nextTrack(); spec();
        for (let i = 0; i < 4; i++) pcm();
        expect(ctx.lead()).toBeCloseTo(LEAD + 4 * PIECE);
        expect(ctx.overlap()).toBeCloseTo(0);
      } finally { done(); }
    });

    it("plays the end of a track repeated alone", () => {
      const { ctx, spec, steady, position, done } = playedTo(99.6);
      try {
        position(0, DURATION);
        spec();
        expect(ctx.lead()).toBeCloseTo(LEAD);
        steady(5);
        expect(ctx.overlap()).toBeCloseTo(0);
        expect(ctx.silence()).toBeCloseTo(0);
      } finally { done(); }
    });

    it("knows the end from the clock when the last positions came late", () => {
      const { ctx, status, done } = playedTo(97);
      try {
        vi.advanceTimersByTime(2900);
        status("none");
        expect(ctx.lead()).toBeCloseTo(LEAD);
      } finally { done(); }
    });

    it("still drops it on Pause", () => {
      const { ctx, status, done } = playedTo(99.6);
      try {
        status("paused");
        expect(ctx.lead()).toBeCloseTo(0);
      } finally { done(); }
    });

    it("still drops the planned sound on Stop and Next before the end", () => {
      for (const action of ["stop", "next", "next, spec first"]) {
        const { ctx, spec, status, nextTrack, done } = playedTo(50);
        try {
          if (action === "stop") status("none");
          if (action === "next") nextTrack();
          if (action !== "stop") spec();
          expect(ctx.lead(), action).toBeCloseTo(0);
        } finally { done(); }
      }
    });

    it("does not take an older track for the one that plays", () => {
      // a radio gives no position: the last one known is the end of the track before
      const { ctx, spec, steady, status, done } = playedTo(99.6);
      try {
        spec(); steady(20); vi.advanceTimersByTime(20000);
        status("none");
        expect(ctx.lead()).toBeCloseTo(0);
      } finally { done(); }
    });

    it("starts the next track with the short delay after a slow opening", () => {
      const { ctx, spec, pcm, nextTrack, done } = playedTo(99.6);
      try {
        nextTrack(); ctx.currentTime += 3; // not a network cut
        spec();
        for (let i = 0; i < 20; i++) pcm();
        expect(ctx.lead()).toBeLessThanOrEqual(0.5 + PIECE);
      } finally { done(); }
    });
  });

  it("gives the media session back on Stop", () => {
    const { mediaSession, setPositionState, done } = listening();
    done();
    expect(mediaSession.setPositionState).toBe(setPositionState);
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
