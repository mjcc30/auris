import { expect, test } from "@playwright/test";

// #170 — Sources : une source activée mais HS doit avoir son switch en bordure d'erreur.

const SOURCES = [
  { id: "mock-ok", name: "NAS OK", enabled: true, kind: "smb", host: "192.168.1.10" },
  { id: "mock-down", name: "YouTube HS", enabled: true, kind: "youtube" },
];

const HEALTH = {
  "mock-ok": { source_id: "mock-ok", ok: true, latency_ms: 87, bytes_read: 0, detail: "sonde OK", checked_at: 0 },
  "mock-down": { source_id: "mock-down", ok: false, latency_ms: null, bytes_read: null, detail: "binaire yt-dlp introuvable", checked_at: 0 },
};

test.describe("Sources — état visuel du switch (#170)", () => {

  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/mock-sources", { data: { sources: SOURCES, health: HEALTH } });
    await page.goto("/");
    await page.locator(".nav-item", { hasText: "Sources" }).click();
    await expect(page.locator(".topbar-title")).toContainText("Sources");
  });

  test("le switch d'une source HS activée a la classe « down » et un title explicatif", async ({ page }) => {

    await test.step("Given deux sources activées, l'une HS", async () => {
      await expect(page.locator(".src-card")).toHaveCount(2);
    });

    await test.step("Then le switch de la source HS est en bordure d'erreur", async () => {
      const down = page.locator(".src-card", { hasText: "YouTube HS" }).locator(".switch");
      await expect(down).toHaveClass(/down/);
      await expect(down).toHaveAttribute("title", /Source en panne/);
      await expect(down).toHaveAttribute("title", /yt-dlp/);
    });

    await test.step("And le switch de la source OK n'a pas la classe « down »", async () => {
      const ok = page.locator(".src-card", { hasText: "NAS OK" }).locator(".switch");
      await expect(ok).not.toHaveClass(/down/);
    });
  });
});
