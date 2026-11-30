import { devices, expect, test, type DeviceDescriptor } from "@playwright/test";

// #190 — matrice e2e multi-devices : aucun débordement horizontal sur les vues
// principales, et le menu contextuel (avec « Supprimer l'enregistrement », #189)
// reste entièrement dans le viewport même quand on clique en bas d'écran.

const SOURCES = [
  { id: "mock-local", name: "Ma musique (PC)", enabled: true, kind: "local" },
];
const HEALTH = {
  "mock-local": { source_id: "mock-local", ok: true, latency_ms: 4, bytes_read: 0, detail: "", checked_at: 0 },
};

const MATRIX: Array<[string, DeviceDescriptor]> = [
  ["Pixel 9", devices["Pixel 9"]],
  ["Pixel 9 Pro", devices["Pixel 9 Pro"]],
  ["iPhone 16", devices["iPhone 16"]],
  ["iPhone 16 Pro Max", devices["iPhone 16 Pro Max"]],
  ["iPhone SE", devices["iPhone SE"]],
  ["Galaxy A55", devices["Galaxy A55"]],
  ["Galaxy Z Fold 6", devices["Galaxy Z Fold 6"]],
  ["iPad Mini", devices["iPad Mini"]],
];

async function openView(p: import("@playwright/test").Page, label: string) {
  const burger = p.locator(".topbar .nav-toggle");
  if (await burger.isVisible()) await burger.click();
  await p.locator(".nav-item", { hasText: label }).click();
  await expect(p.locator(".topbar-title")).toContainText(label);
}

async function expectNoHorizontalOverflow(p: import("@playwright/test").Page) {
  // clientWidth = viewport layout ; window.innerWidth peut être plus grand en
  // émulation mobile si la page déborde (ce qu'on veut justement détecter).
  const r = await p.evaluate(() => ({
    sw: document.scrollingElement?.scrollWidth ?? 0,
    cw: document.documentElement.clientWidth,
  }));
  expect(r.sw, `débordement horizontal : scrollWidth=${r.sw} > clientWidth=${r.cw}`).toBeLessThanOrEqual(r.cw + 1);
}

for (const [name, descriptor] of MATRIX) {
  test.describe(`device ${name} (${descriptor.viewport?.width}x${descriptor.viewport?.height})`, () => {
    test("pas de débordement horizontal + menu enregistrement dans le viewport", async ({ browser, page }) => {
      await page.request.post("/api/__test/reset");
      await page.request.post("/api/__test/mock-sources", { data: { sources: SOURCES, health: HEALTH } });

      const ctx = await browser.newContext({ ...descriptor, baseURL: "http://127.0.0.1:4173" });
      const p = await ctx.newPage();
      try {
        await p.goto("/");

        await test.step("Accueil, Parcourir et Bibliothèque tiennent dans la largeur", async () => {
          await expectNoHorizontalOverflow(p);
          await openView(p, "Parcourir");
          await expectNoHorizontalOverflow(p);
          await openView(p, "Bibliothèque");
          await expectNoHorizontalOverflow(p);
        });

        await test.step("When j'ouvre un enregistrement radio et son menu en bas d'écran", async () => {
          await openView(p, "Parcourir");
          await p.locator(".content .grid .card", { hasText: "Ma musique (PC)" }).click();
          await p.locator(".content .grid .card", { hasText: "Enregistrements radio" }).click();
          await p.locator(".content .grid .card", { hasText: "Radio Test" }).click();
          const card = p.locator(".content .grid .card", { hasText: "Artiste - Titre 1.mp3" });
          await card.scrollIntoViewIfNeeded();
          // Le clic doit partir du bas de l'écran pour reproduire le bug Pixel 9.
          await card.evaluate((el) => el.scrollIntoView({ block: "end" }));
          await card.locator(".card-menu").click();
          await expect(p.locator(".ctx-menu")).toBeVisible();
        });

        await test.step("Then « Supprimer l'enregistrement » est visible ET dans le viewport", async () => {
          const item = p.locator(".ctx-item", { hasText: "Supprimer l'enregistrement" });
          await expect(item).toBeVisible();
          const box = await item.boundingBox();
          const vp = p.viewportSize();
          expect(box!.x, "menu coupé à gauche").toBeGreaterThanOrEqual(0);
          expect(box!.y, "menu coupé en haut").toBeGreaterThanOrEqual(0);
          expect(box!.x + box!.width, `menu dépasse à droite (${box!.x + box!.width} > ${vp!.width})`).toBeLessThanOrEqual(vp!.width + 1);
          expect(box!.y + box!.height, `menu coupé en bas (${box!.y + box!.height} > ${vp!.height}) — #189`).toBeLessThanOrEqual(vp!.height + 1);
        });

        if (descriptor.hasTouch) {
          await test.step("And les entrées du menu font au moins 44 px de haut (cible tactile)", async () => {
            const h = await p.locator(".ctx-menu .ctx-item").first().evaluate((el) => el.getBoundingClientRect().height);
            expect(h).toBeGreaterThanOrEqual(44);
          });
        }
      } finally {
        await ctx.close();
      }
    });
  });
}
