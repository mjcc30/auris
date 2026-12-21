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

test.describe("Réglages : Accès distant — installation Tailscale (#874)", () => {
  test("le binaire géré affiche son statut et le bouton d'installation", async ({ page }) => {
    const g = await openRemoteAccess(page, "not_installed");
    await expect(g.locator(".ra-managed")).toContainText("Non trouvé (cherché : tailscale)");
    await expect(g.getByRole("button", { name: "Installer Tailscale", exact: true })).toBeEnabled();
    // no binary anywhere: the single configure action stays disabled (#880)
    await expect(g.getByRole("button", { name: "Configurer Tailscale" })).toBeDisabled();
    await expect(g.getByRole("button", { name: "Connecter au tailnet" })).toHaveCount(0);
    await expect(g.getByRole("button", { name: "Publier en HTTPS" })).toHaveCount(0);
  });

  test("installer Tailscale demande consentement puis affiche la version", async ({ page }) => {
    const g = await openRemoteAccess(page, "not_installed");
    let dialogMessage = "";
    page.once("dialog", async (d) => { dialogMessage = d.message(); await d.accept(); });
    await g.getByRole("button", { name: "Installer Tailscale", exact: true }).click();
    await expect.poll(() => dialogMessage).toContain("pkgs.tailscale.com");
    await expect(g.locator(".ra-managed")).toContainText("Installé — v1.106.7 (géré par Auris)");
  });

  test("refuser le consentement n'installe rien", async ({ page }) => {
    const g = await openRemoteAccess(page, "not_installed");
    page.once("dialog", (d) => d.dismiss());
    await g.getByRole("button", { name: "Installer Tailscale", exact: true }).click();
    await page.waitForTimeout(300);
    await expect(g.locator(".ra-managed")).toContainText("Non trouvé");
  });

  test("« Configurer Tailscale » affiche l'URL de login headless (#880)", async ({ page }) => {
    const g = await openRemoteAccess(page, "stopped");
    await g.getByRole("button", { name: "Configurer Tailscale" }).click();
    const link = g.locator(".ra-login a");
    await expect(link).toHaveAttribute("href", "https://login.tailscale.com/a/mock874");
    await expect(link).toHaveAttribute("target", "_blank");
  });

  test("« Configurer Tailscale » enchaîne up puis serve et publie Auris (#880)", async ({ page }) => {
    const g = await openRemoteAccess(page, "not_published");
    await g.getByRole("button", { name: "Configurer Tailscale" }).click();
    await expect(g.getByRole("status")).toHaveText("Prêt");
    await expect(g.locator("a.ra-url")).toHaveAttribute("href", "https://auris-mock.tailnet-mock.ts.net");
    await expect(g.getByRole("button", { name: "Tailscale configuré" })).toBeDisabled();
  });
});

test.describe("Réglages : Accès distant — chaîne headless (#880)", () => {
  test("l'URL de login est suivie du poll puis de serve automatique, une seule fois", async ({ page }) => {
    const g = await openRemoteAccess(page, "stopped");
    let serveCalls = 0;
    page.on("request", (r) => { if (r.method() === "POST" && r.url().endsWith("/api/remote-access/tailscale/serve")) serveCalls++; });
    await g.getByRole("button", { name: "Configurer Tailscale" }).click();
    await expect(g.locator(".ra-login")).toBeVisible();
    // the user finishes the login elsewhere: the next status poll sees the new state
    await page.request.post("/api/__test/remote-access", { data: { state: "not_published" } });
    await expect(g.getByRole("status")).toHaveText("Prêt", { timeout: 8000 });
    await expect(g.locator(".ra-login")).toHaveCount(0);
    await expect(g.getByRole("button", { name: "Tailscale configuré" })).toBeDisabled();
    await page.waitForTimeout(3500); // a stray interval would poll again; serve must not rerun
    expect(serveCalls).toBe(1);
  });

  test("le poll s'arrête après ~5 min mais l'URL et Actualiser restent disponibles", async ({ page }) => {
    await page.clock.install();
    const g = await openRemoteAccess(page, "stopped");
    let polls = 0;
    page.on("request", (r) => { if (r.method() === "GET" && r.url().endsWith("/api/remote-access")) polls++; });
    await g.getByRole("button", { name: "Configurer Tailscale" }).click();
    await expect(g.locator(".ra-login")).toBeVisible();
    await page.clock.runFor(6 * 60 * 1000);
    await page.waitForTimeout(300);
    const after = polls;
    expect(after).toBeLessThanOrEqual(101);
    await page.clock.runFor(60 * 1000);
    await page.waitForTimeout(300);
    expect(polls).toBe(after);
    await expect(g.locator(".ra-login a")).toBeVisible();
    await g.getByRole("button", { name: "Actualiser" }).click();
    await expect.poll(() => polls).toBe(after + 1);
  });
});
