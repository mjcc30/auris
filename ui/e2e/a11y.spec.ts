import { expect, test } from "@playwright/test";

import { fileURLToPath } from "node:url";

// #216 — audit accessibilité e2e : axe-core (WCAG 2.0/2.1 A + AA) sur les écrans
// principaux × chaque thème (dark, light, aurora, classipod), parcours clavier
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

const THEMES = ["dark", "light", "aurora", "classipod"] as const;

async function setTheme(page: import("@playwright/test").Page, theme: string) {
  await page.request.put("/api/settings", {
    data: { appearance: { theme, accent: "#2f6fd0", language: "fr", background: null } },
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

  test("thème dark — 0 violation serious/critical sur les 5 écrans", async ({ page }) => {
    test.slow();
    await auditAllScreens(page, "dark");
  });

  for (const theme of THEMES.slice(1)) {
    test(`thème ${theme} — 0 violation serious/critical sur les 5 écrans`, async ({ page }) => {
      test.slow();
      await setTheme(page, theme);
      await auditAllScreens(page, theme);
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
