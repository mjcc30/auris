// #321 — unit tests for the pure WebAudio scheduling helper nextStartTime.
import { describe, expect, it } from "vitest";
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

  it("clamps a stale schedule after a long stall (sleep / hidden tab)", () => {
    // next far ahead: do not wait, resume soon with the standard lookahead
    expect(nextStartTime(60.0, 10.0)).toBeCloseTo(10.12);
    // boundary: exactly maxLead ahead is kept
    expect(nextStartTime(10.5, 10.0)).toBe(10.5);
  });

  it("respects custom leads", () => {
    expect(nextStartTime(1.0, 2.0, 0.02, 0.3, 0.1)).toBeCloseTo(2.02);
    expect(nextStartTime(9.0, 2.0, 0.02, 0.3, 0.1)).toBeCloseTo(2.1);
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
