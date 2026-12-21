import { readdirSync, readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import { readStyles, styleImports } from "./styles/readStyles";

// #899 — styles.css is only an ordered list of imports; the rules live in
// styles/*.css, one responsibility per file, 500 lines at most (AGENTS.md rule 4).

const entry = readFileSync(fileURLToPath(new URL("./styles.css", import.meta.url)), "utf-8");
const dir = new URL("./styles/", import.meta.url);

describe("stylesheet split #899", () => {
  it("styles.css holds imports only", () => {
    const rest = entry.replace(/\/\*[\s\S]*?\*\//g, "").replace(/@import "[^"]+";/g, "");
    expect(rest.trim()).toBe("");
  });

  it("every file of styles/ is imported exactly once", () => {
    const files = readdirSync(dir).filter((f) => f.endsWith(".css")).map((f) => `./styles/${f}`);
    expect([...styleImports()].sort()).toEqual(files.sort());
  });

  it("no file exceeds 500 lines", () => {
    for (const rel of styleImports()) {
      const lines = readFileSync(fileURLToPath(new URL(rel, import.meta.url)), "utf-8").split("\n").length;
      expect(lines, rel).toBeLessThanOrEqual(500);
    }
  });

  it("tokens come first, breakpoints and touch targets after the rules they override", () => {
    const css = readStyles();
    const at = (s: string) => {
      const i = css.indexOf(s);
      expect(i, s).toBeGreaterThanOrEqual(0);
      return i;
    };
    expect(at(":root {")).toBeLessThan(at(".app {"));
    expect(at(".player {")).toBeLessThan(at('[data-theme="light"] .player {'));
    expect(at(".np-panel {")).toBeLessThan(at("@media (max-width: 880px)"));
    expect(at("@media (max-width: 1024px)")).toBeLessThan(at("@media (max-width: 640px)"));
    expect(at("@media (max-width: 640px)")).toBeLessThan(at("@media (pointer: coarse)"));
  });
});
