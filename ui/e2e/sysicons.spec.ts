import { expect, test } from "@playwright/test";

// #436 — icônes système en bas de la sidebar façon Nova (multiroom, veille,
// réveil, alimentation) + modale « Options d'alimentation » façon Nova.

async function setAlarms(page: import("@playwright/test").Page, sleep: number | null, wake: string | null) {
  const s = await page.request.get("/api/settings").then((r) => r.json());
  await page.request.put("/api/settings", {
    data: { ...s, playback: { ...s.playback, sleep_timer: sleep, wake_time: wake } },
  });
}

test.describe("Icônes système de la sidebar (#436)", () => {
  // The PWA service worker can answer fetches before context.route sees them (order-dependent in the full suite).
  test.use({ serviceWorkers: "block" });
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await setAlarms(page, null, null);
    await page.goto("/");
  });

  test("desktop : rangée de 4 icônes avec aria-label, multiroom navigue", async ({ page }) => {
    const row = page.locator(".sidebar .sys-icons");
    await expect(row).toBeVisible();
    const btns = row.locator("button[aria-label]");
    await expect(btns).toHaveCount(4);
    await expect(btns.nth(0)).toHaveAttribute("aria-label", "Multiroom");
    await expect(btns.nth(1)).toHaveAttribute("aria-label", "Minuterie de veille");
    await expect(btns.nth(2)).toHaveAttribute("aria-label", "Réveil");
    await expect(btns.nth(3)).toHaveAttribute("aria-label", "Alimentation");

    await btns.nth(0).click();
    await expect(page.locator(".topbar-title")).toContainText("Multiroom");
    // l'icône multiroom passe active sur la vue courante
    await expect(page.locator(".sidebar .sys-icons button", { hasText: "" }).nth(0)).toHaveClass(/active/);
  });

  test("veille/réveil : état actif quand armés (via /api/alarms dérivé des réglages)", async ({ page }) => {
    await setAlarms(page, 30, "07:30");
    await page.reload();
    const row = page.locator(".sidebar .sys-icons");
    await expect(row.locator("button[aria-label='Minuterie de veille']")).toHaveClass(/active/);
    await expect(row.locator("button[aria-label='Réveil']")).toHaveClass(/active/);
    await expect(row.locator("button[aria-label='Multiroom']")).not.toHaveClass(/active/);
  });

  test("alimentation : modale « Options d'alimentation » (Échap / Annuler ferment, Éteindre en danger)", async ({ page }) => {
    await page.locator(".sidebar .sys-icons button[aria-label='Alimentation']").click();
    const modal = page.locator(".modal-bg .modal", { hasText: "Options d'alimentation" });
    await expect(modal).toBeVisible();
    const foot = modal.locator(".modal-foot");
    await expect(foot.locator(".btn", { hasText: "Redémarrer Auris" })).toBeVisible();
    await expect(foot.locator(".btn", { hasText: "Redémarrer l'appareil" })).toBeVisible();
    const off = foot.locator(".btn.danger", { hasText: "Éteindre l'appareil" });
    await expect(off).toBeVisible();
    // pleine largeur façon #434
    const box = await off.boundingBox();
    const mbox = await modal.boundingBox();
    expect(box!.width).toBeGreaterThan(mbox!.width * 0.8);
    // Annuler ferme
    await foot.locator(".btn.ghost", { hasText: "Annuler" }).click();
    await expect(modal).toHaveCount(0);
  });

  test("alimentation (#771) : affiche l'erreur au lieu d'un faux toast si le redémarrage échoue", async ({ page, context }) => {
    // context.route intercepts requests even when the PWA service worker is active.
    await context.route("**/api/system/reboot", (route) =>
      route.fulfill({
        status: 403,
        contentType: "application/json",
        body: JSON.stringify({ error: "Call to Reboot failed: Access denied — configurer /etc/sudoers.d/auris-power" }),
      }),
    );
    await page.locator(".sidebar .sys-icons button[aria-label='Alimentation']").click();
    const modal = page.locator(".modal-bg .modal", { hasText: "Options d'alimentation" });
    await expect(modal).toBeVisible();
    await modal.locator(".modal-foot .btn", { hasText: "Redémarrer l'appareil" }).click();
    // Modal stays open and displays the actionable backend error; never shows a fake success toast.
    await expect(modal).toBeVisible();
    await expect(modal.locator(".form-error")).toContainText("Access denied");
    await expect(page.locator(".toast")).toContainText("Access denied");
    await expect(page.locator(".toast")).not.toContainText("Redémarrage demandé");
    await expect(page.locator(".toast")).not.toContainText("Redémarrage de l'appareil demandé");
  });

  test("alimentation (#771) : « Redémarrer Auris » appelle /api/system/update/restart et remonte ok=false", async ({ page, context }) => {
    await context.route("**/api/system/update/restart", (route) =>
      route.fulfill({
        status: 200,
        contentType: "application/json",
        body: JSON.stringify({ ok: false, message: "helper privilégié absent" }),
      }),
    );
    await page.locator(".sidebar .sys-icons button[aria-label='Alimentation']").click();
    const modal = page.locator(".modal-bg .modal", { hasText: "Options d'alimentation" });
    await modal.locator(".modal-foot .btn", { hasText: "Redémarrer Auris" }).click();
    await expect(modal).toBeVisible();
    await expect(modal.locator(".form-error")).toContainText("helper privilégié absent");
  });

  test("mobile 412px : la rangée est dans le tiroir de navigation", async ({ page }) => {
    await page.setViewportSize({ width: 412, height: 800 });
    await page.reload();
    await page.locator(".topbar .nav-toggle").click();
    const row = page.locator(".sidebar.open .sys-icons");
    await expect(row).toBeVisible();
    await expect(row.locator("button[aria-label]")).toHaveCount(4);
    // le tiroir se ferme et navigue au clic multiroom
    await row.locator("button[aria-label='Multiroom']").click();
    await expect(page.locator(".topbar-title")).toContainText("Multiroom");
  });
});
