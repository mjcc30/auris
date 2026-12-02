import { expect, test } from "@playwright/test";

import { fileURLToPath } from "node:url";

// #216 — audit accessibilité e2e : axe-core (WCAG 2.0/2.1 A + AA) sur les écrans
// principaux, en thème sombre puis avec un pack de thème (classipod).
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

test.describe("audit a11y axe-core — écrans principaux (#216)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/mock-sources", { data: { sources: SOURCES, health: HEALTH } });
    await page.goto("/");
    await expect(page.locator("footer.player .meta .title")).toContainText("Morceau Un");
  });

  test("Accueil, Bibliothèque, Parcourir, File d'attente, Réglages — 0 violation serious/critical", async ({ page }) => {
    await test.step("Accueil", async () => {
      await expectA11yClean(page, "Accueil");
    });

    for (const [nav, ecran] of [
      ["Bibliothèque", "Bibliothèque"],
      ["Parcourir", "Parcourir"],
      ["File d'attente", "File d'attente"],
      ["Réglages", "Réglages"],
    ] as const) {
      await test.step(ecran, async () => {
        await page.locator(".nav-item", { hasText: nav }).click();
        await expect(page.locator(".topbar-title")).toContainText(nav);
        await expectA11yClean(page, ecran);
      });
    }
  });

  test("panneau « Lecture en cours » ouvert depuis le lecteur", async ({ page }) => {
    await page.locator("footer.player .cover[role='button']").click();
    await expect(page.locator(".np-panel, .now-playing, [class*='np']").first()).toBeVisible();
    await expectA11yClean(page, "Lecture en cours");
  });

  test("Accueil avec le pack de thème classipod — 0 violation serious/critical", async ({ page }) => {
    await page.request.put("/api/settings", {
      data: { appearance: { theme: "classipod", accent: "#2f6fd0", language: "fr", background: null } },
    });
    await page.reload();
    await page.waitForLoadState("networkidle");
    await expect(page.locator("link#auris-theme-pack")).toHaveAttribute("href", /\/api\/packs\/theme\/classipod\.css$/);
    await expectA11yClean(page, "Accueil (classipod)");
  });
});
