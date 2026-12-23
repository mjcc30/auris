import { expect, test } from "@playwright/test";

import { fileURLToPath } from "node:url";

// #216 — audit accessibilité e2e : axe-core (WCAG 2.0/2.1 A + AA) sur les écrans
// principaux × chaque thème (dark, light, theme packs), parcours clavier
// seul avec focus visible, et rôles ARIA des contrôles custom (switch).
// Objectif : 0 violation « serious » ou « critical ».

const AXE_PATH = fileURLToPath(new URL("../node_modules/axe-core/axe.min.js", import.meta.url));

type AxeViolation = { id: string; impact: string; nodes: string[] };

async function axeAudit(page: import("@playwright/test").Page): Promise<AxeViolation[]> {
  await page.addScriptTag({ path: AXE_PATH });
  return page.evaluate(async () => {
    const w = window as unknown as { axe: any };
    const results = await w.axe.run(document, {
      runOnly: { type: "tag", values: ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa"] },
    });
    return results.violations.map((v: any) => ({
      id: v.id as string,
      impact: v.impact as string,
      nodes: (v.nodes as any[]).map((n) => (n.target as string[]).join(" ") + " :: " + JSON.stringify(n.failureSummary)),
    }));
  });
}

async function expectA11yClean(page: import("@playwright/test").Page, screen: string) {
  const violations = await axeAudit(page);
  const blocking = violations.filter((v) => v.impact === "serious" || v.impact === "critical");
  expect(blocking, `axe-core sur « ${screen} » — toutes violations : ${JSON.stringify(violations, null, 2)}`).toEqual([]);
}

const SOURCES = [
  { id: "mock-ok", name: "NAS OK", enabled: true, kind: "smb", host: "192.168.1.10" },
  { id: "mock-down", name: "YouTube HS", enabled: true, kind: "youtube" },
];

const HEALTH = {
  "mock-ok": { source_id: "mock-ok", ok: true, latency_ms: 87, bytes_read: 0, detail: "sonde OK", checked_at: 0 },
  "mock-down": { source_id: "mock-down", ok: false, latency_ms: null, bytes_read: null, detail: "binaire yt-dlp introuvable", checked_at: 0 },
};

const ECRANS: Array<[string, string]> = [
  ["Bibliothèque", "Bibliothèque"],
  ["Parcourir", "Parcourir"],
  ["File d'attente", "File d'attente"],
  ["Réglages", "Réglages"],
];

const BLUE = "#2f6fd0";
const GOLD = "#D4AF37"; // default accent of a fresh install (#900)
const THEMES: Array<[theme: string, accent: string]> = [
  ["dark", GOLD], ["light", GOLD], ["light", BLUE], ["aurora", BLUE], ["aurora", GOLD], ["classipod", BLUE], ["classipod", GOLD],
  ["timon", GOLD], ["timon-light", GOLD],
];

async function setTheme(page: import("@playwright/test").Page, theme: string, accent: string) {
  await page.request.put("/api/settings", {
    data: { appearance: { theme, accent, language: "fr", background: null } },
  });
  await page.reload();
  await page.waitForLoadState("networkidle");
  await expect(page.locator("footer.player .meta .title")).toContainText("Morceau Un");
}

async function auditAllScreens(page: import("@playwright/test").Page, label: string) {
  await test.step("Accueil", async () => {
    await expectA11yClean(page, `${label} — Accueil`);
  });
  for (const [nav, ecran] of ECRANS) {
    await test.step(ecran, async () => {
      await page.locator(".nav-item", { hasText: nav }).click();
      await expect(page.locator(".topbar-title")).toContainText(nav);
      await expectA11yClean(page, `${label} — ${ecran}`);
    });
  }
}

test.describe("audit a11y axe-core — écrans principaux (#216)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/mock-sources", { data: { sources: SOURCES, health: HEALTH } });
    await page.goto("/");
    await expect(page.locator("footer.player .meta .title")).toContainText("Morceau Un");
  });

  for (const [theme, accent] of THEMES) {
    test(`thème ${theme}, accent ${accent} — 0 violation serious/critical sur les 5 écrans`, async ({ page }) => {
      test.slow();
      await setTheme(page, theme, accent);
      await auditAllScreens(page, `${theme} ${accent}`);
    });
  }

  test("panneau « Lecture en cours » ouvert depuis le lecteur", async ({ page }) => {
    await page.locator("footer.player .cover[role='button']").click();
    await expect(page.locator(".np-panel, .now-playing").first()).toBeVisible();
    await expectA11yClean(page, "Lecture en cours");
  });

  test("contraste forcé (prefers-contrast: more) — Accueil reste sans violation serious", async ({ page }) => {
    await page.emulateMedia({ contrast: "more" });
    await expectA11yClean(page, "Accueil (prefers-contrast: more)");
  });

  test("parcours clavier seul — focus toujours visible", async ({ page }) => {
    for (let i = 0; i < 15; i++) {
      await page.keyboard.press("Tab");
      const info = await page.evaluate(() => {
        const el = document.activeElement as HTMLElement | null;
        if (!el || el === document.body) return null;
        const cs = getComputedStyle(el);
        return {
          tag: el.tagName,
          cls: String(el.className).slice(0, 60),
          text: (el.textContent ?? "").trim().slice(0, 30),
          outlineStyle: cs.outlineStyle,
          outlineWidth: cs.outlineWidth,
          shadow: cs.boxShadow !== "none",
        };
      });
      expect(info, `Tab #${i} : focus tombé sur <body>`).not.toBeNull();
      const visible = info!.outlineStyle === "solid" && parseFloat(info!.outlineWidth) >= 2;
      expect(visible, `Tab #${i} : focus NON visible — ${JSON.stringify(info)}`).toBe(true);
    }
  });

  test("clavier — ouvrir « Lecture en cours » (Enter) puis fermer (Échap)", async ({ page }) => {
    await page.locator("footer.player .cover[role='button']").focus();
    await page.keyboard.press("Enter");
    const panel = page.locator(".np-panel, .now-playing").first();
    await expect(panel).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(panel).toBeHidden();
  });

  test("contrôles custom — le switch a role=switch + aria-checked qui bascule au clavier", async ({ page }) => {
    await page.locator(".nav-item", { hasText: "Réglages" }).click();
    await expect(page.locator(".topbar-title")).toContainText("Réglages");
    // #461 : Système est dépliée par défaut — ouvrir « Lecture » pour ses switches
    const lecture = page.locator(".set-group").filter({ has: page.locator(".set-group-title", { hasText: /^Lecture$/ }) });
    await lecture.locator(".set-group-head").click();
    const sw = lecture.locator("button.switch[role='switch']").first();
    await expect(sw).toHaveAttribute("aria-checked", /^(true|false)$/);
    await sw.focus();
    const put = page.waitForRequest((r) => r.method() === "PUT" && r.url().includes("/api/settings"), { timeout: 5000 });
    await page.keyboard.press("Enter");
    await put; // activation clavier = requête de mise à jour envoyée
  });
});

// #900 — the saved accent, written inline, used to override the light theme.
// Contrast of the elements axe does not measure (focus ring, icons, seek fill)
// or only sees in one state (active chip, active tab), on the painted colours.
const ACCENT_VARS = ["--accent", "--accent-dark", "--accent-ink", "--on-accent"];

const accentVarsOf = (page: import("@playwright/test").Page) => page.evaluate((names) => {
  const cs = getComputedStyle(document.documentElement);
  return names.map((n) => cs.getPropertyValue(n).trim());
}, ACCENT_VARS);

/** Lowest WCAG contrast of a painted colour of `selector` over bg, surface and surface-high. */
async function worstContrast(page: import("@playwright/test").Page, selector: string, prop: string): Promise<number> {
  return page.locator(selector).first().evaluate((el, prop) => {
    const ctx = document.createElement("canvas").getContext("2d", { willReadFrequently: true })!;
    const luminance = (color: string) => {
      ctx.fillStyle = color;
      ctx.fillRect(0, 0, 1, 1);
      const [r, g, b] = [...ctx.getImageData(0, 0, 1, 1).data].map((c) => {
        const s = c / 255;
        return s <= 0.04045 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
      });
      return 0.2126 * r + 0.7152 * g + 0.0722 * b;
    };
    const root = getComputedStyle(document.documentElement);
    const fg = luminance(getComputedStyle(el).getPropertyValue(prop));
    return Math.min(...["--bg", "--surface", "--surface-high"].map((v) => {
      const bg = luminance(root.getPropertyValue(v).trim());
      return (Math.max(fg, bg) + 0.05) / (Math.min(fg, bg) + 0.05);
    }));
  }, prop);
}

test.describe("accent per theme (#900)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.goto("/");
  });

  for (const [theme, accent] of [
    ["light", GOLD], ["light", "#fff3a0"], ["light", "#0000ff"], ["timon", GOLD], ["timon-light", GOLD], ["timon-light", "#fff3a0"],
  ]) {
    test(`${theme}, accent ${accent}: ring, tab, chip, icon and seek fill are readable`, async ({ page }) => {
      await setTheme(page, theme, accent);

      await page.keyboard.press("Tab");
      expect.soft(await worstContrast(page, ":focus-visible", "outline-color"), "focus ring").toBeGreaterThanOrEqual(3);
      expect.soft(await worstContrast(page, "footer.player .seek input", "accent-color"), "seek fill").toBeGreaterThanOrEqual(3);
      expect.soft(await worstContrast(page, ".nav-item.active svg", "color"), "active icon").toBeGreaterThanOrEqual(3);

      await page.locator(".nav-item", { hasText: "Recherche" }).click();
      await page.locator(".search-hero input").fill("a");
      await page.locator(".search-hero input").press("Enter");
      expect.soft(await worstContrast(page, ".chip-btn.active", "color"), "active chip text").toBeGreaterThanOrEqual(4.5);
      expect.soft(await worstContrast(page, ".chip-btn.active", "border-top-color"), "active chip border").toBeGreaterThanOrEqual(3);

      await page.setViewportSize({ width: 390, height: 844 });
      await page.locator(".tab-item").first().click();
      expect.soft(await worstContrast(page, ".tab-item.active", "color"), "active tab text").toBeGreaterThanOrEqual(4.5);
    });
  }

  test("dark keeps the exact accent values it had, also after a visit to light", async ({ page }) => {
    const gold = ["#D4AF37", "#c09b23", "#D4AF37", "#000000"];
    await setTheme(page, "dark", GOLD);
    expect(await accentVarsOf(page)).toEqual(gold);
    await setTheme(page, "light", GOLD);
    expect(await accentVarsOf(page)).not.toEqual(gold);
    await setTheme(page, "dark", GOLD);
    expect(await accentVarsOf(page)).toEqual(gold);
    await setTheme(page, "dark", "#0000ff");
    // only the ink changes, for an accent too dark to be read as text (#901)
    expect(await accentVarsOf(page)).toEqual(["#0000ff", "#0000eb", "#8080ff", "#ffffff"]);
  });

  test("system follows the OS live: light values in light, dark values in dark", async ({ page }) => {
    await setTheme(page, "light", GOLD);
    const light = await accentVarsOf(page);
    await page.emulateMedia({ colorScheme: "dark" });
    await setTheme(page, "system", GOLD);
    const dark = await accentVarsOf(page);
    expect(dark).toEqual(["#D4AF37", "#c09b23", "#D4AF37", "#000000"]);
    await page.emulateMedia({ colorScheme: "light" });
    await expect.poll(() => accentVarsOf(page)).toEqual(light);
    await page.emulateMedia({ colorScheme: "dark" });
    await expect.poll(() => accentVarsOf(page)).toEqual(dark);
  });
});
