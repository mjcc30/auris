import { expect, test } from "@playwright/test";

// #175 — actions rapides du panneau « Lecture en cours » : sélection 1 à 3 dans
// Réglages → Apparence (ordre personnalisable, persisté en localStorage), boutons
// affichés en haut du panneau.

async function openSettingsGroup(p: import("@playwright/test").Page, group: string) {
  const burger = p.locator(".topbar .nav-toggle");
  if (await burger.isVisible()) await burger.click();
  await p.locator(".nav-item", { hasText: "Réglages" }).click();
  await expect(p.locator(".topbar-title")).toContainText("Réglages");
  await p.locator(".set-group", { hasText: group }).locator(".set-group-head").click();
}

test.describe("Actions rapides du lecteur (#175)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.goto("/");
    await page.evaluate(() => localStorage.removeItem("auris:quick-actions"));
    await page.reload();
  });

  test("Réglages : 3 actions par défaut, max 3, persistance localStorage après rechargement", async ({ page }) => {
    await openSettingsGroup(page, "Apparence");
    const row = page.locator(".set-row", { hasText: "Actions rapides du lecteur" });
    await expect(row).toHaveCount(1);
    // 5 actions proposées, 3 actives par défaut
    await expect(row.locator(".qa-item")).toHaveCount(5);
    await expect(row.locator(".qa-item.on")).toHaveCount(3);
    // activer une 4e action est refusé (toast « 3 actions maximum »)
    await row.locator('button.switch[aria-label="Enregistrer la radio"]').click();
    await expect(row.locator(".qa-item.on")).toHaveCount(3);
    await expect(page.locator(".toast")).toContainText("3 actions maximum");
    // désactiver « Mode karaoké » -> 2 actives, persisté
    await row.locator('button.switch[aria-label="Mode karaoké « Sing »"]').click();
    await expect(row.locator(".qa-item.on")).toHaveCount(2);
    await page.reload();
    await openSettingsGroup(page, "Apparence");
    const row2 = page.locator(".set-row", { hasText: "Actions rapides du lecteur" });
    await expect(row2.locator(".qa-item.on")).toHaveCount(2);
  });

  test("le panneau « Lecture en cours » affiche les actions choisies dans l'ordre", async ({ page }) => {
    // personnalise : share + record + karaoke, dans cet ordre
    await page.evaluate(() => localStorage.setItem("auris:quick-actions", JSON.stringify(["share", "record", "karaoke"])));
    await page.reload();
    // ouvre le panneau via la pochette de la barre de lecture
    await page.locator("footer.player .cover").click();
    const panel = page.locator(".np-panel");
    await expect(panel).toHaveCount(1);
    const btns = panel.locator(".np-quick .np-qbtn");
    await expect(btns).toHaveCount(3);
    await expect(btns.nth(0)).toHaveAttribute("aria-label", "Partager le lien");
    await expect(btns.nth(1)).toHaveAttribute("aria-label", "Enregistrer la radio");
    await expect(btns.nth(2)).toHaveAttribute("aria-label", "Mode karaoké « Sing »");
    // « Enregistrer la radio » est désactivé hors flux live
    await expect(btns.nth(1)).toBeDisabled();
  });
});
