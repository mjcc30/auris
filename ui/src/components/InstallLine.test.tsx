// #898 — the install offer: one line under the header, and its Settings entry.
// Rendered with react-dom/server (static markup), as NowPlayingPanel.test.tsx;
// the clicks are covered by e2e/pwa-install-898.spec.ts.

import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it, vi } from "vitest";

import { readStyles } from "../styles/readStyles";

const IPHONE = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) Version/18.0 Mobile/15E148 Safari/604.1";
const PIXEL = "Mozilla/5.0 (Linux; Android 15; Pixel 9) Chrome/130.0.0.0 Mobile Safari/537.36";
const PC = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/130.0.0.0 Safari/537.36";

/** Both components in a browser with this user agent, on fresh module state. */
async function render(ua: string, { ready = false, installed = false, dismissed = false } = {}) {
  const media = (q: string) => ({ matches: q === "(pointer: coarse)" ? ua !== PC : installed && q === "(display-mode: standalone)" });
  const win = Object.assign(new EventTarget(), { matchMedia: media });
  vi.stubGlobal("window", win);
  vi.stubGlobal("navigator", { userAgent: ua, platform: "", maxTouchPoints: ua === PC ? 0 : 5 });
  vi.stubGlobal("localStorage", { getItem: () => (dismissed ? "1" : null), setItem: () => {}, removeItem: () => {} });
  vi.resetModules();
  const { InstallLine } = await import("./InstallLine");
  const { InstallRow } = await import("../views/settings/InstallRow");
  if (ready) win.dispatchEvent(Object.assign(new Event("beforeinstallprompt"), { prompt: async () => {} }));
  return { line: renderToStaticMarkup(<InstallLine />), row: renderToStaticMarkup(<InstallRow say={() => {}} />) };
}

afterEach(() => vi.unstubAllGlobals());

describe("InstallLine (#898)", () => {
  it("Android: text, Add button and close button", async () => {
    const { line } = await render(PIXEL, { ready: true });
    expect(line).toContain("écran d&#x27;accueil");
    expect(line).toContain("Ajouter</button>");
    expect(line).toContain('aria-label="Fermer"');
  });

  it("Android without the browser's prompt: nothing", async () => {
    expect((await render(PIXEL)).line).toBe("");
  });

  it("iOS: one sentence with the share icon, no Add button", async () => {
    const { line } = await render(IPHONE);
    expect(line).toContain("Partager");
    expect(line).toContain("<svg");
    expect(line).not.toContain("{icon}");
    expect(line).not.toContain("Ajouter</button>");
    expect(line).toContain('aria-label="Fermer"');
  });

  it("computer, installed app or closed line: nothing", async () => {
    expect((await render(PC, { ready: true })).line).toBe("");
    expect((await render(IPHONE, { installed: true })).line).toBe("");
    expect((await render(PIXEL, { ready: true, dismissed: true })).line).toBe("");
  });

  it("stays in the page flow: no floating button is left", () => {
    const css = readStyles();
    expect(css).not.toContain(".install-btn");
    const rule = /\.install-line \{([^}]*)\}/.exec(css)?.[1] ?? "";
    expect(rule).toContain("display: flex");
    expect(rule).not.toContain("position");
  });
});

describe("InstallRow, Settings > System (#898)", () => {
  it("Android: Add button when the browser is ready, its menu otherwise", async () => {
    expect((await render(PIXEL, { ready: true })).row).toContain("Ajouter</button>");
    const { row } = await render(PIXEL);
    expect(row).toContain("menu du navigateur");
    expect(row).not.toContain("Ajouter</button>");
  });

  it("offers the line again only once it was closed", async () => {
    expect((await render(IPHONE)).row).not.toContain("Proposer à nouveau");
    const { row } = await render(IPHONE, { dismissed: true });
    expect(row).toContain("Partager");
    expect(row).toContain("Proposer à nouveau");
  });

  it("computer: a hint, and the button when the browser can install", async () => {
    const { row } = await render(PC);
    expect(row).toContain("Sur un téléphone");
    expect(row).not.toContain("<button");
    expect((await render(PC, { ready: true })).row).toContain("Ajouter</button>");
  });

  it("installed app: no entry", async () => {
    expect((await render(IPHONE, { installed: true })).row).toBe("");
  });
});
