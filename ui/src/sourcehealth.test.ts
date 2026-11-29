import { describe, expect, it } from "vitest";
import { labelOf, SLOW_LATENCY_MS, statusOf } from "./sourcehealth";
import type { SourceHealth } from "./api";

const h = (over: Partial<SourceHealth> = {}): SourceHealth => ({
  source_id: "s1",
  ok: true,
  latency_ms: 120,
  bytes_read: 262144,
  detail: "OK",
  checked_at: 1_700_000_000,
  ...over,
});

describe("sourcehealth", () => {
  it("statusOf : unknown sans sonde", () => {
    expect(statusOf(undefined)).toBe("unknown");
    expect(statusOf(null)).toBe("unknown");
    expect(labelOf(undefined)).toBe("non testée");
  });
  it("statusOf : down si ok=false même avec latence", () => {
    expect(statusOf(h({ ok: false, latency_ms: 10 }))).toBe("down");
    expect(labelOf(h({ ok: false }))).toBe("HS");
  });
  it("statusOf : slow au-delà du seuil", () => {
    expect(statusOf(h({ latency_ms: SLOW_LATENCY_MS }))).toBe("ok");
    expect(statusOf(h({ latency_ms: SLOW_LATENCY_MS + 1 }))).toBe("slow");
    expect(statusOf(h({ latency_ms: null }))).toBe("ok");
  });
  it("labelOf : OK avec latence", () => {
    expect(labelOf(h({ latency_ms: 87 }))).toBe("OK 87 ms");
    expect(labelOf(h({ latency_ms: null }))).toBe("OK");
  });
});
