import { expect, test } from "@playwright/test";

// #160 — Parcourir sans source sélectionnée = racine « Toutes les sources ».

const SOURCES = [
  { id: "mock-local", name: "Ma musique (PC)", enabled: true, kind: "local" },
  { id: "mock-nas", name: "NAS — FLAC", enabled: true, kind: "smb", host: "192.168.1.10" },
  { id: "mock-jam", name: "Jamendo", enabled: false, kind: "jamendo" },
];
const HEALTH = {
  "mock-local": { source_id: "mock-local", ok: true, latency_ms: 4, bytes_read: 0, detail: "", checked_at: 0 },
  "mock-nas": { source_id: "mock-nas", ok: false, latency_ms: null, bytes_read: null, detail: "hôte injoignable 192.168.1.10:445", checked_at: 0 },
};

test.describe("Parcourir — racine « Toutes les sources » (#160)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/mock-sources", { data: { sources: SOURCES, health: HEALTH } });
    await page.goto("/");
  });

  test("sans source sélectionnée, Parcourir liste les sources actives avec leur santé", async ({ page }) => {
    await test.step("When j'ouvre Parcourir depuis la sidebar", async () => {
      await page.locator(".nav-item", { hasText: "Parcourir" }).click();
      await expect(page.locator(".topbar-title")).toContainText("Parcourir");
    });

    await test.step("Then la racine affiche « Toutes les sources » avec les 2 sources actives (la désactivée est masquée)", async () => {
      await expect(page.locator(".content h1")).toContainText("Toutes les sources");
      const cards = page.locator(".content .grid .card");
      await expect(cards).toHaveCount(2);
      await expect(cards.nth(0)).toContainText("Ma musique (PC)");
      await expect(cards.nth(1)).toContainText("NAS — FLAC");
    });

    await test.step("And la pastille de santé HS du NAS est rouge", async () => {
      await expect(page.locator(".content .grid .card", { hasText: "NAS — FLAC" }).locator(".dot.down")).toHaveCount(1);
      await expect(page.locator(".content .grid .card", { hasText: "Ma musique (PC)" }).locator(".dot.on")).toHaveCount(1);
    });
  });

  test("cliquer une source navigue dans son arborescence, et le fil d'Ariane revient à « Toutes les sources »", async ({ page }) => {
    await page.locator(".nav-item", { hasText: "Parcourir" }).click();
    await page.locator(".content .grid .card", { hasText: "NAS — FLAC" }).click();
    await expect(page.locator(".content h1")).toContainText("NAS — FLAC");
    await expect(page.locator(".content .grid .card")).toHaveCount(1);

    await page.locator(".content .grid .card", { hasText: "flac" }).click();
    await expect(page.locator(".content h1")).toContainText("flac");

    await test.step("When je remonte à « Toutes les sources » via le fil d'Ariane", async () => {
      await page.locator(".crumb .crumb-btn", { hasText: "Toutes les sources" }).click();
      await expect(page.locator(".content h1")).toContainText("Toutes les sources");
      await expect(page.locator(".content .grid .card")).toHaveCount(2);
    });
  });
});
