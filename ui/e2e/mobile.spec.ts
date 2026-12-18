import { expect, test, type Page } from "@playwright/test";

// #378 — smartphone ~412 px (Pixel 6 Pro, 412x915 CSS) : pas de débordement
// horizontal de la page, colonnes secondaires des tableaux masquées, lignes de
// Réglages empilées, nom des cartes de sources visible, contrôles du playerbar
// dans le viewport. Le viewport mobile est posé par test.use ci-dessous.

const MOBILE = { width: 412, height: 915 };

const SOURCES = [
  { id: "mock-local", name: "Ma musique sur le PC de salon (FLAC)", enabled: true, kind: "local" },
  { id: "mock-nas", name: "NAS Synology — bibliothèque familiale très volumineuse", enabled: true, kind: "smb", host: "192.0.2.129", path: "musique" },
  { id: "mock-deezer", name: "Deezer — extraits 30 s", enabled: true, kind: "deezer" },
];
const HEALTH = {
  "mock-local": { source_id: "mock-local", ok: true, latency_ms: 4, bytes_read: 0, detail: "", checked_at: 0 },
  "mock-nas": { source_id: "mock-nas", ok: false, latency_ms: null, bytes_read: null, detail: "hôte injoignable", checked_at: 0 },
  "mock-deezer": { source_id: "mock-deezer", ok: true, latency_ms: 112, bytes_read: 0, detail: "", checked_at: 0 },
};

async function openView(page: Page, label: string) {
  // Le tiroir est off-canvas (translateX) : clic DOM direct, plus fiable qu'un
  // clic Playwright actionability à 412px.
  await page.evaluate((lbl) => {
    const items = Array.from(document.querySelectorAll(".nav-item")) as HTMLElement[];
    const it = items.find((el) => el.textContent && el.textContent.trim().startsWith(lbl));
    if (it) it.click();
  }, label);
  await expect(page.locator(".topbar-title").first()).toContainText(label.slice(0, 6));
  await page.waitForTimeout(400);
}

async function noPageOverflow(page: Page) {
  const m = await page.evaluate(() => ({
    vw: window.innerWidth,
    sw: document.documentElement.scrollWidth,
    vh: window.innerHeight,
    sh: document.documentElement.scrollHeight,
  }));
  expect(m.sw, `scrollWidth=${m.sw} > innerWidth=${m.vw}`).toBeLessThanOrEqual(m.vw + 1);
  // #786: only .content scrolls; a scrolling page drags the player and tab bar off-screen.
  expect(m.sh, `scrollHeight=${m.sh} > innerHeight=${m.vh}`).toBeLessThanOrEqual(m.vh + 1);
}

test.describe("Responsive mobile 412x915 (#378)", () => {
  test.use({ viewport: MOBILE });

  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/mock-sources", { data: { sources: SOURCES, health: HEALTH } });
    await page.request.post("/api/queue/clear");
    await page.request.post("/api/queue/append", {
      data: { uris: ["auris://local/un-titre-vraiment-tres-long-pour-tester-412px-01", "auris://local/un-titre-vraiment-tres-long-pour-tester-412px-02", "auris://local/un-titre-vraiment-tres-long-pour-tester-412px-03"] },
    });
    await page.goto("/");
    await expect(page.locator(".topbar-title").first()).toBeVisible();
  });

  test("le document déclare un viewport mobile (width=device-width)", async ({ page }) => {
    // Garde-fou déploiement : sans cette balise, Chrome Android affiche la page
    // en viewport 980px puis la réduit — c'est ce qui a rendu Auris illisible
    // sur Pixel 6 Pro avec un vieux build déployé.
    const content = await page.evaluate(() => document.querySelector('meta[name="viewport"]')?.getAttribute("content") ?? "");
    expect(content).toContain("width=device-width");
  });

  test("pas de débordement de la page (horizontal ni vertical) sur les vues clés", async ({ page }) => {
    await noPageOverflow(page); // accueil
    for (const label of ["Bibliothèque", "Parcourir", "Radios", "File d'attente", "Listes de lecture", "Favoris", "Sources", "Multiroom", "Plugins", "Téléchargements", "Réglages"]) {
      await openView(page, label);
      await test.step(`vue ${label}`, async () => { await noPageOverflow(page); });
    }
  });

  test("File d'attente : colonnes Artiste et Album masquées à 412 px", async ({ page }) => {
    await openView(page, "File d'attente");
    await expect(page.locator(".tracks thead th", { hasText: "Artiste" })).toBeHidden();
    await expect(page.locator(".tracks thead th", { hasText: "Album" })).toBeHidden();
    await noPageOverflow(page);
  });

  test("Accueil : les actions d'une ligne de tableau tiennent sur une seule ligne", async ({ page }) => {
    const actions = page.locator(".tracks tbody tr").first().locator("td:last-child .icon-btn");
    await expect(actions.first()).toBeVisible();
    const tops = await actions.evaluateAll((els) => els.map((el) => Math.round(el.getBoundingClientRect().top)));
    expect(new Set(tops).size, `actions empilées verticalement: tops=${tops}`).toBe(1);
    const lastTd = page.locator(".tracks tbody tr").first().locator("td:last-child");
    const r = await lastTd.evaluate((el) => el.getBoundingClientRect());
    expect(r.right).toBeLessThanOrEqual(MOBILE.width + 1);
  });

  test("Sources : le nom de chaque carte est visible et dans le viewport", async ({ page }) => {
    await openView(page, "Sources");
    const names = page.locator(".src-card .src-name");
    await expect(names.first()).toBeVisible();
    const count = await names.count();
    for (let i = 0; i < count; i++) {
      const r = await names.nth(i).evaluate((el) => el.getBoundingClientRect());
      expect(r.width, `nom de carte ${i} invisible (width=${r.width})`).toBeGreaterThan(40);
      expect(r.right, `nom de carte ${i} tronqué (right=${r.right})`).toBeLessThanOrEqual(MOBILE.width + 1);
    }
    await noPageOverflow(page);
  });

  test("Réglages : chaque ligne est empilée (label au-dessus du contrôle)", async ({ page }) => {
    await openView(page, "Réglages");
    const row = page.locator(".set-row").first();
    await expect(row).toBeVisible();
    const dir = await row.evaluate((el) => getComputedStyle(el).flexDirection);
    expect(dir).toBe("column");
    await noPageOverflow(page);
  });

  test("Playerbar : les libellés de temps restent dans le viewport", async ({ page }) => {
    const spans = page.locator(".player .seek span");
    await expect(spans.first()).toBeVisible();
    const n = await spans.count();
    for (let i = 0; i < n; i++) {
      const r = await spans.nth(i).evaluate((el) => el.getBoundingClientRect());
      expect(r.right, `libellé seek ${i} tronqué (right=${r.right})`).toBeLessThanOrEqual(MOBILE.width + 1);
    }
  });
});

test.describe("Mobile: the page itself never scrolls (#786)", () => {
  test.use({ viewport: MOBILE });

  test("Accueil : seule la zone de contenu défile, barre de lecture et onglets restent en bas", async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.goto("/");
    await expect(page.locator("table.tracks").first()).toBeVisible();
    const m = await page.evaluate(() => ({
      vh: window.innerHeight,
      sh: document.documentElement.scrollHeight,
      tabBottom: Math.round(document.querySelector(".tabbar")!.getBoundingClientRect().bottom),
    }));
    expect(m.sh, `scrollHeight=${m.sh} > innerHeight=${m.vh}`).toBeLessThanOrEqual(m.vh + 1);
    expect(m.tabBottom).toBe(m.vh);
  });
});
