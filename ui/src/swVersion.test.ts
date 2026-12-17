import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { describe, expect, it } from "vitest";

import { SW_VERSION_TOKEN, stampSwVersion } from "./swVersion";

describe("service worker cache versioning (#562)", () => {
  it("public/sw.js uses the build version token instead of a hardcoded cache name", () => {
    const sw = readFileSync(resolve(__dirname, "../public/sw.js"), "utf8");
    expect(sw).toContain(SW_VERSION_TOKEN);
  });

  it("stampSwVersion embeds a deterministic hash derived from index.html", () => {
    const sw = `const SHELL = "auris-shell-${SW_VERSION_TOKEN}";`;
    const htmlA = '<script src="/assets/index-aaaa1111.js"></script>';
    const htmlB = '<script src="/assets/index-bbbb2222.js"></script>';

    const outA1 = stampSwVersion(sw, htmlA);
    const outA2 = stampSwVersion(sw, htmlA);
    const outB = stampSwVersion(sw, htmlB);

    expect(outA1).not.toContain(SW_VERSION_TOKEN);
    expect(outA1).toMatch(/^const SHELL = "auris-shell-[0-9a-f]{12}";$/);
    expect(outA1).toBe(outA2);
    expect(outB).not.toBe(outA1);
  });

  it("main.tsx registers /sw.js with updateViaCache: none", () => {
    const main = readFileSync(resolve(__dirname, "./main.tsx"), "utf8");
    expect(main).toMatch(/register\(\s*["']\/sw\.js["']\s*,\s*\{\s*updateViaCache:\s*["']none["']\s*\}\s*\)/);
  });
});
