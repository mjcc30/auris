import { expect, test } from "@playwright/test";

// Automix beat-matched (#121) : bascule dans les Réglages (section Lecture),
// durée max du fondu 0–12 s, persisté via PUT /api/settings.

test.describe("Automix beat-matched", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    // /api/__test/reset ne touche pas aux réglages : on remet automix à OFF
    // (merge pour ne pas écraser les autres clés playback).
    const cur = await (await page.request.get("/api/settings")).json();
    await page.request.put("/api/settings", { data: { playback: { ...cur.playback, automix: false, automix_max_secs: 8 } } });
    await page.goto("/");
  });

  test("le réglage automix est persisté dans /api/settings", async ({ page }) => {
    await test.step("Given les réglages ouverts sur la section Lecture", async () => {
await page.locator(".nav-item", { hasText: "Réglages" }).click();
      // #461 : Système est dépliée par défaut — ouvrir « Lecture » pour voir ses réglages
      await page.locator(".set-group", { has: page.locator(".set-group-title", { hasText: /^Lecture$/ }) }).locator(".set-group-head").click();
      await expect(page.locator("button.switch[aria-label='Automix']")).toHaveCount(1);
      await expect(page.locator("button.switch[aria-label='Automix']")).toHaveAttribute("aria-checked", "false");
      // le slider n'est visible que si automix est actif
      await expect(page.locator("input[type='range'][aria-label='Durée max du fondu Automix']")).toHaveCount(0);
    });

    await test.step("When j'active l'automix", async () => {
      await page.locator("button.switch[aria-label='Automix']").click();
    });

    await test.step("Then playback.automix vaut true côté API et le slider 0–12 s apparaît", async () => {
      await expect(page.locator("button.switch[aria-label='Automix']")).toHaveAttribute("aria-checked", "true");
      const slider = page.locator("input[type='range'][aria-label='Durée max du fondu Automix']");
      await expect(slider).toHaveCount(1);
      await expect(slider).toHaveAttribute("max", "12");
      const res = await page.request.get("/api/settings");
      const settings = await res.json();
      expect(settings.playback.automix).toBe(true);
      expect(settings.playback.automix_max_secs).toBe(8);
    });

    await test.step("And je peux régler la durée max du fondu", async () => {
      const slider = page.locator("input[type='range'][aria-label='Durée max du fondu Automix']");
      await slider.fill("12");
      const res = await page.request.get("/api/settings");
      const settings = await res.json();
      expect(settings.playback.automix_max_secs).toBe(12);
      await slider.fill("0");
      const res2 = await page.request.get("/api/settings");
      expect((await res2.json()).playback.automix_max_secs).toBe(0);
    });
  });

  test("désactiver l'automix masque le slider et persiste automix=false", async ({ page }) => {
    const cur = await (await page.request.get("/api/settings")).json();
    await page.request.put("/api/settings", { data: { playback: { ...cur.playback, automix: true, automix_max_secs: 5 } } });
    await page.goto("/");
    await page.locator(".nav-item", { hasText: "Réglages" }).click();
    // #461 : ouvrir « Lecture » (Système est dépliée par défaut)
    await page.locator(".set-group", { has: page.locator(".set-group-title", { hasText: /^Lecture$/ }) }).locator(".set-group-head").click();
    await expect(page.locator("button.switch[aria-label='Automix']")).toHaveAttribute("aria-checked", "true");
    await expect(page.locator("input[type='range'][aria-label='Durée max du fondu Automix']")).toHaveCount(1);
    await page.locator("button.switch[aria-label='Automix']").click();
    await expect(page.locator("button.switch[aria-label='Automix']")).toHaveAttribute("aria-checked", "false");
    await expect(page.locator("input[type='range'][aria-label='Durée max du fondu Automix']")).toHaveCount(0);
    const settings = await (await page.request.get("/api/settings")).json();
    expect(settings.playback.automix).toBe(false);
    expect(settings.playback.automix_max_secs).toBe(5); // la durée est conservée
  });
});
