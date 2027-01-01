// The appearance kept in the browser (#1136): what applyAppearance writes, and what
// the inline scripts of index.html put back on a reload, on a small fake document.
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { AppearanceSettings } from "./api";

const KEY = "auris:appearance";
const GOLD = "#d4af37";
const PACKS: Record<string, string> = {
  aurora: ":root { --bg: #0b1020; --accent: #7c5cff; }",
  classipod: ":root { color-scheme: light; --bg: #cfd3d9; --accent: #2f6fd0; }",
};
const BUILTIN: Record<string, Record<string, string>> = {
  dark: { "--bg": "#121212", "--accent": GOLD, "--accent-ink": GOLD, "--accent-dark": "#b59224", "--on-accent": "#121212" },
  light: { "--bg": "#f5f5f5", "--accent": "#7a5e14", "--accent-ink": "#63490e", "--accent-dark": "#63490e", "--on-accent": "#ffffff" },
};
const SCRIPTS = [...readFileSync(resolve(__dirname, "../index.html"), "utf8").matchAll(/<script>([\s\S]*?)<\/script>/g)]
  .map((m) => m[1]).join("\n");

class Style {
  private map = new Map<string, string>();
  setProperty(name: string, value: string) { if (value) this.map.set(name, value); else this.map.delete(name); }
  removeProperty(name: string) { this.map.delete(name); }
  getPropertyValue(name: string) { return this.map.get(name) ?? ""; }
  [Symbol.iterator]() { return this.map.keys(); }
  get cssText() { return [...this.map].map(([k, v]) => `${k}: ${v};`).join(" "); }
  set cssText(text: string) {
    this.map = new Map(text.split(";").filter((d) => d.includes(":"))
      .map((d) => [d.slice(0, d.indexOf(":")).trim(), d.slice(d.indexOf(":") + 1).trim()]));
  }
  get backgroundImage() { return this.getPropertyValue("background-image"); }
  set backgroundImage(v: string) { this.setProperty("background-image", v); }
  set backgroundSize(v: string) { this.setProperty("background-size", v); }
  set backgroundAttachment(v: string) { this.setProperty("background-attachment", v); }
}

interface El {
  id: string; href: string; textContent: string; dataset: Record<string, string>; sheet: object | null;
  onload?: () => void; onerror?: () => void; remove: () => void;
}

/** A new document, as after a reload; `localStorage` stays. */
function fakePage(prefersLight = false) {
  const elements: El[] = [];
  const element = (): El => {
    const el: El = {
      id: "", href: "", textContent: "", dataset: {}, sheet: null,
      remove: () => { const i = elements.indexOf(el); if (i >= 0) elements.splice(i, 1); },
    };
    return el;
  };
  const attach = (el: El) => { elements.push(el); };
  const root = { dataset: {} as Record<string, string>, style: new Style(), appendChild: attach };
  const meta = {
    content: "#121212",
    setAttribute(_: string, v: string) { this.content = v; },
    getAttribute() { return this.content; },
  };
  const document = {
    documentElement: root, head: { appendChild: attach }, body: { style: new Style() },
    createElement: element, querySelector: () => meta,
    getElementById: (id: string) => elements.find((e) => e.id === id) ?? null,
  };
  const matchMedia = () => ({ matches: prefersLight });
  // the variables of the sheet on screen: the kept copy is after the link, so it wins
  const computed = () => {
    const kept = document.getElementById("auris-kept-theme");
    const link = document.getElementById("auris-theme-pack");
    const sheet = kept?.textContent ?? (link?.sheet ? PACKS[/theme\/(.+)\.css/.exec(link.href)![1]] : "");
    const base = BUILTIN[root.dataset.theme ?? "dark"];
    return {
      colorScheme: sheet.includes("color-scheme: light") ? "light" : "dark",
      getPropertyValue: (n: string) =>
        root.style.getPropertyValue(n) || new RegExp(`${n}:\\s*([^;}]+)`).exec(sheet)?.[1].trim() || base[n] || "",
    };
  };
  vi.stubGlobal("document", document);
  vi.stubGlobal("window", { matchMedia });
  vi.stubGlobal("matchMedia", matchMedia);
  vi.stubGlobal("getComputedStyle", computed);
  return {
    root, meta, body: document.body,
    element: (id: string) => document.getElementById(id),
    accent: () => computed().getPropertyValue("--accent"),
    head: () => new Function(SCRIPTS)(),
    /** The pack sheet answers, as the server has it now. */
    async sheetAnswers() {
      const link = document.getElementById("auris-theme-pack")!;
      const css = PACKS[/theme\/(.+)\.css/.exec(link.href)![1]];
      if (css === undefined) { link.onerror?.(); return; }
      link.sheet = {};
      link.onload?.();
      await new Promise((done) => setTimeout(done, 0));
    },
  };
}

let stored: Map<string, string>;
const storage = {
  getItem: (k: string) => stored.get(k) ?? null,
  setItem: (k: string, v: string) => { stored.set(k, v); },
  removeItem: (k: string) => { stored.delete(k); },
};

const settings = (theme: string, more: Partial<AppearanceSettings> = {}) =>
  ({ theme, accent: "#D4AF37", language: "en", background: null, theme_settings: {}, text_scale: "default", ...more }) as AppearanceSettings;

/** One visit: the scripts of index.html, then the app with a new module state. */
async function visit(prefersLight = false) {
  const page = fakePage(prefersLight);
  page.head();
  vi.resetModules();
  const { applyAppearance } = await import("./applyAppearance");
  return { ...page, apply: applyAppearance };
}

async function visitAndApply(theme: string, more: Partial<AppearanceSettings> = {}) {
  const page = await visit();
  page.apply(settings(theme, more));
  if (page.element("auris-theme-pack")) await page.sheetAnswers();
  return page;
}

beforeEach(() => {
  stored = new Map();
  vi.stubGlobal("localStorage", storage);
  vi.stubGlobal("fetch", async (url: string) => {
    const css = PACKS[/theme\/(.+)\.css/.exec(url)![1]];
    return { ok: css !== undefined, text: async () => css };
  });
});
afterEach(() => { vi.unstubAllGlobals(); });

describe("the kept appearance (#1136)", () => {
  it("puts a theme pack back before the settings answer", async () => {
    await visitAndApply("aurora");
    const page = await visit();
    expect(page.element("auris-kept-theme")?.textContent).toBe(PACKS.aurora);
    expect(page.accent()).toBe("#7c5cff");
    expect(page.meta.content).toBe("#0b1020");
  });

  it("puts back the light theme, an accent, a large text and a picture", async () => {
    await visitAndApply("light", { accent: "#2f6fd0", text_scale: "large", background: "/picture.png" });
    const page = await visit();
    expect(page.root.dataset).toEqual({ theme: "light", scheme: "light" });
    expect(page.root.style.getPropertyValue("--accent")).toBe("#2f6fd0");
    expect(page.root.style.getPropertyValue("--text-scale")).toBe("1.15");
    expect(page.body.style.backgroundImage).toContain('url("/picture.png")');
    expect(page.meta.content).toBe("#f5f5f5");
  });

  it("system: follows the preference the browser has on the reload", async () => {
    await visitAndApply("system");
    expect((await visit(true)).root.dataset.theme).toBe("light");
    expect((await visit(false)).root.dataset.theme).toBe("dark");
  });

  it("theme changed elsewhere: the old copy stays on screen until the new sheet is there", async () => {
    await visitAndApply("aurora");
    const page = await visit();
    page.apply(settings("classipod"));
    expect(page.accent()).toBe("#7c5cff");
    await page.sheetAnswers();
    expect(page.element("auris-kept-theme")).toBeNull();
    expect(page.accent()).toBe("#2f6fd0");
    expect((await visit()).element("auris-kept-theme")?.textContent).toBe(PACKS.classipod);
  });

  it("theme changed to a built-in one: nothing of the pack stays", async () => {
    await visitAndApply("aurora", { theme_settings: { density: "compact" } });
    const page = await visit();
    page.apply(settings("light"));
    expect(page.element("auris-kept-theme")).toBeNull();
    expect(page.root.style.getPropertyValue("--ts-density")).toBe("");
    const next = await visit();
    expect(next.element("auris-kept-theme")).toBeNull();
    expect(next.root.dataset.theme).toBe("light");
  });

  it("theme removed: default colours, and its copy is forgotten", async () => {
    await visitAndApply("aurora");
    const page = await visit();
    page.apply(settings("gone"));
    await page.sheetAnswers();
    expect(page.element("auris-kept-theme")).toBeNull();
    expect(page.element("auris-theme-pack")).toBeNull();
    expect(page.accent().toLowerCase()).toBe(GOLD);
    expect(stored.has(KEY)).toBe(false);
  });

  it("storage full: the theme applies as before, and no old copy stays", async () => {
    await visitAndApply("aurora");
    vi.stubGlobal("localStorage", { ...storage, setItem: () => { throw new Error("QuotaExceededError"); } });
    const page = await visitAndApply("light");
    expect(page.root.dataset.theme).toBe("light");
    expect(stored.has(KEY)).toBe(false);
  });

  it("storage refused: the theme applies as before", async () => {
    const refused = () => { throw new Error("SecurityError"); };
    vi.stubGlobal("localStorage", { getItem: refused, setItem: refused, removeItem: refused });
    const page = await visitAndApply("aurora");
    expect(page.accent()).toBe("#7c5cff");
  });

  it("keeps nothing over the size limit, and reads nothing over it", async () => {
    await visitAndApply("light");
    const huge = "x".repeat(400_000);
    await visitAndApply("light", { background: `/${huge}` });
    expect(stored.has(KEY)).toBe(false);
    const look = { theme: "light", scheme: "light", style: "", color: "#fff" };
    stored.set(KEY, JSON.stringify({ dark: look, light: look, css: huge }));
    expect((await visit()).root.dataset.theme).toBeUndefined();
    stored.set(KEY, "not json");
    expect((await visit()).root.dataset.theme).toBeUndefined();
  });
});
