import { expect, test } from "@playwright/test";

// #438 — états vides façon Nova : composant .empty-state (icône + titre +
// description + actions) sur Accueil sans source, File d'attente vide,
// Listes de lecture vides et Recherche sans résultat.

test.describe("états vides #438", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.put("/api/settings", {
      data: { appearance: { theme: "dark", background: null, accent: "#D4AF37", language: "fr", theme_settings: {}, text_scale: "default", calm_player: true } },
    });
    await page.goto("/");
  });

  test("Accueil sans source : état vide + action « Ajouter une source » mène à Sources", async ({ page }) => {
    const empty = page.locator(".empty-state");
    await expect(empty).toHaveCount(1);
    await expect(empty).toBeVisible();
    await expect(empty.locator(".empty-ic svg")).toBeVisible();
    await expect(empty.locator(".empty-title")).toHaveText("Aucune source");
    await expect(empty.locator(".empty-desc")).toContainText("Sources");
    await empty.locator(".empty-actions .btn", { hasText: "Ajouter une source" }).click();
    await expect(page.locator(".topbar-title")).toHaveText("Sources");
  });

  test("File d'attente vidée : état vide + action « Parcourir »", async ({ page }) => {
    await page.locator(".nav-item", { hasText: "File d'attente" }).click();
    await expect(page.locator("table.tracks tbody tr")).toHaveCount(3);
    await page.locator(".toolbar .btn", { hasText: "Vider" }).click();
    const empty = page.locator(".empty-state");
    await expect(empty).toBeVisible();
    await expect(empty.locator(".empty-title")).toHaveText("La file d'attente est vide.");
    await expect(empty.locator(".empty-desc")).toContainText("Ajoutez des morceaux");
    await empty.locator(".empty-actions .btn", { hasText: "Parcourir" }).click();
    await expect(page.locator(".topbar-title")).toHaveText("Parcourir");
  });

  test("Listes de lecture vides : action « Nouvelle liste » ouvre la modale", async ({ page }) => {
    await page.locator(".nav-item", { hasText: "Listes de lecture" }).click();
    const empty = page.locator(".empty-state");
    await expect(empty).toBeVisible();
    await expect(empty.locator(".empty-title")).toHaveText("Aucune liste");
    await expect(empty.locator(".empty-desc")).toContainText("file d'attente");
    await empty.locator(".empty-actions .btn", { hasText: "Nouvelle liste" }).click();
    await expect(page.locator(".modal h2", { hasText: "Nouvelle liste" })).toBeVisible();
  });

  test("Recherche sans résultat : état vide « Aucun résultat pour … »", async ({ page }) => {
    await page.locator(".nav-item", { hasText: "Recherche" }).click();
    const input = page.locator(".search-hero input");
    await input.fill("zzzzqqqq");
    await input.press("Enter");
    const empty = page.locator(".empty-state");
    await expect(empty).toBeVisible();
    await expect(empty.locator(".empty-title")).toContainText("Aucun résultat pour « zzzzqqqq »");
    await expect(empty.locator(".empty-desc")).toContainText("autre mot-clé");
    await expect(empty.locator(".empty-actions")).toHaveCount(0);
  });

  test("mobile 412px (Pixel 6 Pro) : état vide de la file centré horizontalement", async ({ page }) => {
    await page.setViewportSize({ width: 412, height: 915 });
    await page.reload();
    await page.evaluate(() => {
      const items = Array.from(document.querySelectorAll(".nav-item")) as HTMLElement[];
      items.find((el) => el.textContent?.includes("File d'attente"))?.click();
    });
    await expect(page.locator("table.tracks tbody tr")).toHaveCount(3);
    await page.locator(".toolbar .btn", { hasText: "Vider" }).click();
    const empty = page.locator(".empty-state");
    await expect(empty).toBeVisible();
    const box = await empty.boundingBox();
    expect(box).not.toBeNull();
    expect(Math.abs(box!.x + box!.width / 2 - 206)).toBeLessThan(24);
  });
});
