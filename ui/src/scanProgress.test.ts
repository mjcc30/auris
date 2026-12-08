import { describe, expect, it } from "vitest";

import { scanPct, scanPhaseKind } from "./scanProgress";

describe("scanPhaseKind (#319)", () => {
  it("normalise les phases connues en minuscules", () => {
    expect(scanPhaseKind({ phase: "collect" })).toBe("collect");
    expect(scanPhaseKind({ phase: "probe" })).toBe("probe");
    expect(scanPhaseKind({ phase: "done" })).toBe("done");
    expect(scanPhaseKind({ phase: "idle" })).toBe("idle");
  });

  it("toute valeur inconnue ou absente retombe sur idle", () => {
    expect(scanPhaseKind({ phase: "???" })).toBe("idle");
    expect(scanPhaseKind({})).toBe("idle");
    expect(scanPhaseKind({ phase: undefined })).toBe("idle");
  });
});

describe("scanPct (#319)", () => {
  it("progression sonde : pourcentage arrondi de scanned/total", () => {
    expect(scanPct({ running: true, phase: "probe", scanned: 0, total: 8, added: 0, errors: 0 })).toBe(0);
    expect(scanPct({ running: true, phase: "probe", scanned: 3, total: 8, added: 3, errors: 0 })).toBe(38);
    expect(scanPct({ running: true, phase: "probe", scanned: 8, total: 8, added: 8, errors: 0 })).toBe(100);
  });

  it("phase collect sans total connu : indéterminé (null)", () => {
    expect(scanPct({ running: true, phase: "collect", scanned: 0, total: 0, added: 0, errors: 0 })).toBeNull();
  });

  it("borné entre 0 et 100 même si les compteurs déconnent", () => {
    expect(scanPct({ running: true, phase: "probe", scanned: 12, total: 8, added: 0, errors: 0 })).toBe(100);
    expect(scanPct({ running: true, phase: "probe", scanned: -3, total: 8, added: 0, errors: 0 })).toBe(0);
  });
});
