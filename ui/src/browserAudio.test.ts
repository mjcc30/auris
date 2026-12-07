// #321 — unit tests for the pure WebAudio scheduling helper nextStartTime.
import { describe, expect, it } from "vitest";
import { nextStartTime } from "./browserAudio";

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
