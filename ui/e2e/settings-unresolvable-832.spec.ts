import { expect, test } from "@playwright/test";

// #832 — réglage « Titre introuvable » (playback.on_unresolvable) dans
// Réglages → Lecture : arrêter la lecture ou passer au suivant quand une
// piste de la file ne peut pas être résolue. Persisté via PUT /api/settings.

test.describe("réglage « Titre introuvable » (#832)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    // /api/__test/reset ne touche pas aux réglages : on remet « stop »
    // (merge pour ne pas écraser les autres clés playback).
    const cur = await (await page.request.get("/api/settings")).json();
    await page.request.put("/api/settings", { data: { playback: { ...cur.playback, on_unresolvable: "stop" } } });
    await page.goto("/");
    await page.locator(".nav-item", { hasText: "Réglages" }).click();
    // #461 : Système est dépliée par défaut — ouvrir « Lecture » pour voir ses réglages
    await page.locator(".set-group", { has: page.locator(".set-group-title", { hasText: /^Lecture$/ }) }).locator(".set-group-head").click();
  });

  test("la ligne « Titre introuvable » propose arrêter / passer au suivant et persiste le choix", async ({ page }) => {
    const row = page.locator(".set-row", { hasText: "Titre introuvable" });
    await expect(row).toHaveCount(1);
    const select = row.locator("select");
    await expect(select).toHaveValue("stop");

    await test.step("When je choisis « Passer au suivant »", async () => {
      await select.selectOption("skip");
    });

    await test.step("Then playback.on_unresolvable vaut « skip » côté API", async () => {
      await expect(select).toHaveValue("skip");
      const settings = await (await page.request.get("/api/settings")).json();
      expect(settings.playback.on_unresolvable).toBe("skip");
    });

    await test.step("And je reviens à « Arrêter la lecture »", async () => {
      await select.selectOption("stop");
      const settings = await (await page.request.get("/api/settings")).json();
      expect(settings.playback.on_unresolvable).toBe("stop");
    });
  });
});
