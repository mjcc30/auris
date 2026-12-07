import { expect, test } from "@playwright/test";

// #319 — feedback du scan : barre de progression pendant le scan, toast de résumé à la fin.

const NAS = [{ id: "nas", name: "musique", enabled: true, kind: "smb", host: "192.168.50.129", share: "musique" }];

test.describe("Scan de la bibliothèque (#319)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/mock-sources", { data: { sources: NAS, health: {} } });
    await page.goto("/");
    await page.locator(".nav-item", { hasText: "Bibliothèque" }).click();
    await expect(page.locator(".topbar-title")).toContainText("Bibliothèque");
  });

  test("cliquer sur Scanner affiche la progression puis le résumé final", async ({ page }) => {
    const btn = page.getByRole("button", { name: "Scanner la source" });
    await expect(btn).toBeVisible();
    await btn.click();

    // la barre de progression apparaît avec la phase et les compteurs
    const bar = page.locator(".scan-progress");
    await expect(bar).toBeVisible();
    await expect(bar.locator(".scan-progress-label")).toContainText(/Sonde \d+ \/ 5|Découverte/);
    await expect(bar.locator(".scan-progress-track .fill")).toBeVisible();

    // le mock termine le scan après quelques polls : la barre disparaît
    await expect(bar).toBeHidden({ timeout: 15000 });
    await expect(page.locator(".toast")).toContainText("Scan terminé");
  });

  test("tant que le scan tourne, le bouton reste désactivé", async ({ page }) => {
    const btn = page.getByRole("button", { name: /Scanner la source|Scan…/ });
    await btn.click();
    await expect(page.locator(".scan-progress")).toBeVisible();
    await expect(page.getByRole("button", { name: "Scan…" })).toBeDisabled();
    await expect(page.locator(".scan-progress")).toBeHidden({ timeout: 15000 });
  });
});
