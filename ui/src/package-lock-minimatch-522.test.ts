import { readFileSync } from "node:fs";

import { fileURLToPath } from "node:url";

import { describe, expect, it } from "vitest";

// #522 — Dependabot alerts #18 (DoS globparts, patched 11.0.1) and
// #21 (escape(), patched 11.0.8): no minimatch >=7.0.0 <11.0.8 may remain
// in the lock. The package.json overrides push everything to ^11.0.10;
// this test blocks a lock regression (e.g. a stale nested copy like
// vite-plugin-istanbul/node_modules/minimatch@10.2.6).

const lock = JSON.parse(
  readFileSync(fileURLToPath(new URL("../package-lock.json", import.meta.url)), "utf-8"),
) as { packages: Record<string, { version: string }> };

function cmp(a: string, b: string): number {
  const pa = a.split(".").map(Number);
  const pb = b.split(".").map(Number);
  for (let i = 0; i < 3; i++) {
    if (pa[i] !== pb[i]) return pa[i] - pb[i];
  }
  return 0;
}

describe("package-lock.json — no vulnerable minimatch (#522)", () => {
  it("every locked minimatch is outside the vulnerable range >=7.0.0 <11.0.8", () => {
    const entries = Object.entries(lock.packages).filter(([k]) =>
      k.endsWith("node_modules/minimatch"),
    );
    expect(entries.length).toBeGreaterThan(0);
    for (const [path, p] of entries) {
      const vulnerable = cmp(p.version, "7.0.0") >= 0 && cmp(p.version, "11.0.8") < 0;
      expect(vulnerable, `${path}@${p.version} is vulnerable (alerts #18/#21)`).toBe(false);
    }
  });
});
