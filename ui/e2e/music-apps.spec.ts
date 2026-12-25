import { expect, test, type Page } from "@playwright/test";

// #1087 — Settings > Music apps: one switch for Subsonic, MPD and the DLNA
// speaker, their real address with a Copy button, how to sign in, a warning
// without an access token, and none of it anywhere else.

const openSection = async (page: Page, title: string) => {
  await page.locator(".set-group-head", { has: page.getByText(title, { exact: true }) }).click();
};

const openSettings = async (page: Page) => {
  await page.goto("/");
  await page.locator(".nav-item", { hasText: "Réglages" }).click();
};

test.beforeEach(async ({ page }) => {
  await page.request.post("/api/__test/reset");
});

test("three switches that are saved, and the real addresses", async ({ page, context }) => {
  await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  await openSettings(page);
  await openSection(page, "Applications musicales");
  const apps = page.locator(".music-apps");
  // the browser is on 127.0.0.1: the address of the server on the network is shown
  await expect(apps.getByText("http://192.0.2.10:4173", { exact: true })).toBeVisible();
  await expect(apps.getByText("http://192.0.2.10:3000/dlna/desc.xml")).toBeVisible();
  await expect(apps.getByText("6600", { exact: true })).toBeVisible();

  for (const name of ["API Subsonic", "Serveur MPD", "Enceinte DLNA"]) {
    const sw = apps.getByRole("switch", { name });
    await expect(sw).toHaveAttribute("aria-checked", "true");
    await sw.click();
    await expect(sw).toHaveAttribute("aria-checked", "false");
  }
  const saved = await (await page.request.get("/api/settings")).json();
  expect(saved.network).toMatchObject({ subsonic_server: false, mpd_server: false, dlna_renderer: false });

  await apps.getByRole("button", { name: "Copier : API Subsonic, Adresse" }).click();
  await expect(page.locator(".toast")).toContainText("Copié");
  expect(await page.evaluate(() => navigator.clipboard.readText())).toBe("http://192.0.2.10:4173");
});

test("without a token, a warning that leads to the token setting", async ({ page }) => {
  await openSettings(page);
  await openSection(page, "Applications musicales");
  const warning = page.locator(".ma-warn");
  await expect(warning).toContainText("tout appareil du réseau");
  await warning.getByRole("button", { name: "Définir un jeton d'accès" }).click();
  await expect(page.locator("#set-access-token")).toBeInViewport();
});

test("with a token, how to sign in and no warning", async ({ page }) => {
  const settings = await (await page.request.get("/api/settings")).json();
  await page.request.put("/api/settings", { data: { ...settings, system: { ...settings.system, access_token: "e2e-token-1087" } } });
  await openSettings(page);
  await openSection(page, "Applications musicales");
  await expect(page.locator(".music-apps")).toContainText("Un jeton d'accès est défini");
  await expect(page.locator(".ma-warn")).toHaveCount(0);
  await expect(page.locator(".music-apps")).not.toContainText("e2e-token-1087");
});

test("a port taken by another program is told", async ({ page }) => {
  await page.request.post("/api/__test/music-apps", { data: { mpd_error: "port_in_use" } });
  await openSettings(page);
  await openSection(page, "Applications musicales");
  await expect(page.locator(".music-apps").getByRole("alert")).toContainText("déjà utilisé");
});

test("no setting is left in Share or Network", async ({ page }) => {
  await openSettings(page);
  for (const title of ["Partage", "Réseau"]) {
    await openSection(page, title);
    const body = page.locator(".set-group.open .set-group-body");
    await expect(body).toBeVisible();
    await expect(body).not.toContainText(/Subsonic|MPD|DLNA/);
  }
});

test("on a phone, the section does not overflow", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto("/");
  await page.evaluate(() => {
    ([...document.querySelectorAll(".nav-item")] as HTMLElement[]).find((el) => el.textContent?.trim().startsWith("Réglages"))?.click();
  });
  await openSection(page, "Applications musicales");
  await expect(page.locator(".music-apps")).toBeVisible();
  const overflow = await page.locator(".music-apps").evaluate((el) =>
    [...el.querySelectorAll("*")].filter((e) => e.getBoundingClientRect().right > window.innerWidth).length,
  );
  expect(overflow).toBe(0);
});
