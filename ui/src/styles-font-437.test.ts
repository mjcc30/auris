import { existsSync, readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

// #437 — webfont Inter embarquée (woff2, subset latin) au lieu de dépendre
// des polices système. Comportement réel couvert par e2e/font.spec.ts.

const css = readFileSync(fileURLToPath(new URL("./styles.css", import.meta.url)), "utf-8");
const pub = (rel: string) => fileURLToPath(new URL(`../public/${rel}`, import.meta.url));

describe("webfont Inter embarquée #437", () => {
  it("fichiers woff2 présents dans ui/public/fonts (magic wOF2)", () => {
    for (const f of ["fonts/inter-latin-400-normal.woff2", "fonts/inter-latin-600-normal.woff2"]) {
      const p = pub(f);
      expect(existsSync(p), `${f} absent`).toBe(true);
      const head = readFileSync(p).subarray(0, 4).toString("latin1");
      expect(head).toBe("wOF2");
    }
  });

  it("@font-face Inter 400 + 600, woff2 local, font-display: swap", () => {
    const faces = css.match(/@font-face\s*\{[^}]+\}/gs) ?? [];
    const inter = faces.filter((f) => /font-family:\s*["']?Inter["']?/i.test(f));
    expect(inter.length).toBeGreaterThanOrEqual(2);
    const has = (weight: number, file: string) =>
      inter.some((f) => f.includes(`font-weight: ${weight}`) && f.includes(`/fonts/${file}`) && f.includes("font-display: swap"));
    expect(has(400, "inter-latin-400-normal.woff2")).toBe(true);
    expect(has(600, "inter-latin-600-normal.woff2")).toBe(true);
  });

  it("la pile --font commence par Inter et garde les fallbacks système", () => {
    const m = css.match(/--font:\s*([^;]+);/);
    expect(m).not.toBeNull();
    const stack = m![1];
    expect(stack.trimStart().toLowerCase().startsWith('"inter"')).toBe(true);
    expect(stack).toMatch(/sans-serif/);
    expect(stack).toMatch(/-apple-system|BlinkMacSystemFont|Segoe UI/);
  });
});
