import { expect, test } from "@playwright/test";

// Mode karaoké « Sing » (#119) : bascule dans les Réglages (section Lecture),
// persistée via PUT /api/settings, et exposée dans playback.karaoke.

test.describe("karaoké « Sing »", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    // /api/__test/reset ne touche pas aux réglages : on remet karaoké à OFF
    // (merge pour ne pas écraser les autres clés playback).
    const cur = await (await page.request.get("/api/settings")).json();
    await page.request.put("/api/settings", { data: { playback: { ...cur.playback, karaoke: false, karaoke_intensity: 70 } } });
    await page.goto("/");
  });

  test("le réglage karaoké est persisté dans /api/settings", async ({ page }) => {
    await test.step("Given les réglages ouverts sur la section Lecture", async () => {
await page.locator(".nav-item", { hasText: "Réglages" }).click();
      // #461 : Système est dépliée par défaut — ouvrir « Lecture » pour voir ses réglages
      await page.locator(".set-group", { has: page.locator(".set-group-title", { hasText: /^Lecture$/ }) }).locator(".set-group-head").click();
      await expect(page.locator("button.switch[aria-label='karaoké']")).toHaveCount(1);
      await expect(page.locator("button.switch[aria-label='karaoké']")).toHaveAttribute("aria-checked", "false");
    });

    await test.step("When j'active le karaoké", async () => {
      await page.locator("button.switch[aria-label='karaoké']").click();
    });

    await test.step("Then playback.karaoke vaut true côté API et le slider d'intensité apparaît", async () => {
      await expect(page.locator("button.switch[aria-label='karaoké']")).toHaveAttribute("aria-checked", "true");
      await expect(page.locator("input[type='range'][aria-label='Intensité karaoké']")).toHaveCount(1);
      const res = await page.request.get("/api/settings");
      const settings = await res.json();
      expect(settings.playback.karaoke).toBe(true);
      expect(settings.playback.karaoke_intensity).toBe(70);
    });

    await test.step("And je peux régler l'intensité", async () => {
      const slider = page.locator("input[type='range'][aria-label='Intensité karaoké']");
      await slider.fill("35");
      const res = await page.request.get("/api/settings");
      const settings = await res.json();
      expect(settings.playback.karaoke_intensity).toBe(35);
    });
  });
});
