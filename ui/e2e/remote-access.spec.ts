import { expect, test, type Page } from "@playwright/test";

// #850 — Réglages → Accès distant (Tailscale, lecture seule) : les quatre états
// servis par le mock (POST /api/__test/remote-access), les commandes à copier,
// l'avertissement jeton et la case behind_tls_proxy.

async function openRemoteAccess(p: Page, state: string) {
  await p.request.post("/api/__test/reset");
  await p.request.post("/api/__test/remote-access", { data: { state } });
  await p.goto("/");
  const burger = p.locator(".topbar .nav-toggle");
  if (await burger.isVisible()) await burger.click();
  await p.locator(".nav-item", { hasText: "Réglages" }).click();
  const group = p.locator(".set-group", { hasText: "Accès distant" });
  await group.locator(".set-group-head").click();
  return group;
}

test.describe("Réglages : Accès distant (#850)", () => {
  test("Tailscale non installé : aucune étape cochée", async ({ page }) => {
    const g = await openRemoteAccess(page, "not_installed");
    await expect(g.getByRole("status")).toHaveText("Tailscale non installé");
    await expect(g.locator(".ra-steps li")).toHaveCount(3);
    await expect(g.locator(".ra-steps li input:checked")).toHaveCount(0);
    await expect(g.locator(".ra-url")).toHaveCount(0);
  });

  test("Tailscale arrêté : première étape cochée", async ({ page }) => {
    const g = await openRemoteAccess(page, "stopped");
    await expect(g.getByRole("status")).toHaveText("Tailscale arrêté");
    await expect(g.locator(".ra-steps li input:checked")).toHaveCount(1);
  });

  test("Pas encore publié : deux étapes cochées, port 8443 proposé", async ({ page }) => {
    const g = await openRemoteAccess(page, "not_published");
    await expect(g.getByRole("status")).toHaveText("Pas encore publié");
    await expect(g.locator(".ra-steps li input:checked")).toHaveCount(2);
    await expect(g.locator(".ra-cmd").nth(2)).toContainText("tailscale serve --bg --https=8443 http://127.0.0.1:3000");
  });

  test("Prêt : adresse https cliquable, trois étapes cochées", async ({ page }) => {
    const g = await openRemoteAccess(page, "ready");
    await expect(g.getByRole("status")).toHaveText("Prêt");
    await expect(g.locator(".ra-steps li input:checked")).toHaveCount(3);
    const link = g.locator("a.ra-url");
    await expect(link).toHaveAttribute("href", "https://auris-mock.tailnet-mock.ts.net");
    await expect(link).toHaveAttribute("target", "_blank");
  });

  test("Copier met la commande dans le presse-papiers", async ({ page, context }) => {
    await context.grantPermissions(["clipboard-read", "clipboard-write"], { origin: "http://127.0.0.1:4173" });
    const g = await openRemoteAccess(page, "not_published");
    await g.locator(".ra-steps li").nth(1).getByRole("button", { name: /Copier la commande/ }).click();
    expect(await page.evaluate(() => navigator.clipboard.readText())).toBe("tailscale up");
  });

  test("sans jeton : bloc « À surveiller » qui mène au réglage du jeton", async ({ page }) => {
    const g = await openRemoteAccess(page, "not_published");
    await expect(g.locator(".ra-watch")).toContainText("À surveiller");
    await g.getByRole("button", { name: "Configurer le jeton d'accès" }).click();
    const sys = page.locator(".set-group", { hasText: "Système" });
    await expect(sys).toHaveClass(/open/);
    await expect(page.locator("#set-access-token")).toBeVisible();
  });

  test("avec un jeton configuré : plus d'avertissement après Actualiser", async ({ page }) => {
    const g = await openRemoteAccess(page, "not_published");
    await expect(g.locator(".ra-watch")).toBeVisible();
    await page.request.put("/api/settings", { data: { ...(await (await page.request.get("/api/__test/raw-settings")).json()), system: { device_name: "Auris Mock", access_token: "secret-token" } } });
    await g.getByRole("button", { name: "Actualiser" }).click();
    await expect(g.locator(".ra-watch")).toHaveCount(0);
  });

  test("la case proxy TLS écrit le réglage system.behind_tls_proxy", async ({ page }) => {
    const g = await openRemoteAccess(page, "not_published");
    const box = g.getByLabel(/HTTPS terminé par un proxy/);
    await expect(box).not.toBeChecked();
    await box.click(); // controlled by the saved setting: the state flips once PUT /api/settings answered
    await expect.poll(async () => (await (await page.request.get("/api/__test/raw-settings")).json()).system.behind_tls_proxy).toBe(true);
    await expect(box).toBeChecked();
  });

  test("aucune commande n'est exécutée : pas de bouton Exécuter/Lancer", async ({ page }) => {
    const g = await openRemoteAccess(page, "not_installed");
    await expect(g.getByRole("button", { name: /Exécuter|Lancer|Run/ })).toHaveCount(0);
  });
});
