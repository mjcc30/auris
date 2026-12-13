import { expect, test } from "@playwright/test";

// #172 — Accueil : la rangée « Vos sources » est remontée en haut de la page
// (visible sans scroll à 1600×900) et chaque carte affiche la pastille de
// santé de la source (verte OK / rouge HS).

const SOURCES = [
  { id: "mock-ok", name: "NAS OK", enabled: true, kind: "smb", host: "192.168.1.10" },
  { id: "mock-down", name: "YouTube HS", enabled: true, kind: "youtube" },
];

const HEALTH = {
  "mock-ok": { source_id: "mock-ok", ok: true, latency_ms: 87, bytes_read: 0, detail: "sonde OK", checked_at: 0 },
  "mock-down": { source_id: "mock-down", ok: false, latency_ms: null, bytes_read: null, detail: "binaire yt-dlp introuvable", checked_at: 0 },
};

test.describe("Accueil — rangée « Vos sources » (#172)", () => {

  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/mock-sources", { data: { sources: SOURCES, health: HEALTH } });
    await page.goto("/");
  });

  test("« Vos sources » précède « Titres récents » et affiche une pastille de santé par source", async ({ page }) => {

    const rail = page.locator(".rail-sec", { has: page.locator("h2", { hasText: "Vos sources" }) });
    await expect(rail).toBeVisible();

    await test.step("Given deux sources mockées (une OK, une HS)", async () => {
      await expect(rail.locator(".card")).toHaveCount(2);
    });

    await test.step("Then la rangée « Vos sources » apparaît avant « Titres récents » dans le DOM", async () => {
      const before = await page.evaluate(() => {
        const hs = Array.from(document.querySelectorAll("h2"));
        const src = hs.find((h) => h.textContent?.includes("Vos sources"));
        const recent = hs.find((h) => h.textContent?.includes("Titres récents"));
        if (!src || !recent) return null;
        return !!(src.compareDocumentPosition(recent) & Node.DOCUMENT_POSITION_FOLLOWING);
      });
      expect(before).toBe(true);
    });

    await test.step("And chaque carte de source a sa pastille (verte « on » / rouge « down ») avec infobulle", async () => {
      const okCard = rail.locator(".card", { hasText: "NAS OK" });
      await expect(okCard.locator(".cover .dot")).toHaveClass(/on/);
      await expect(okCard.locator(".cover .dot")).toHaveAttribute("title", /OK 87 ms/);
      const downCard = rail.locator(".card", { hasText: "YouTube HS" });
      await expect(downCard.locator(".cover .dot")).toHaveClass(/down/);
      await expect(downCard.locator(".cover .dot")).toHaveAttribute("title", /yt-dlp/);
    });
  });

  test("cartes sources façon Nova (#459) : carte plate, cover sans ombre, sous-titre sans doublon", async ({ page }) => {
    await page.request.post("/api/__test/mock-sources", { data: { sources: [...SOURCES, { id: "mock-arc", name: "Internet Archive", enabled: true, kind: "archive" }], health: HEALTH } });
    await page.goto("/");
    const rail = page.locator(".rail-sec", { has: page.locator("h2", { hasText: "Vos sources" }) });
    const cards = rail.locator(".card");
    await expect(cards).toHaveCount(3);
    await expect(cards.first()).toHaveClass(/src-tile/);
    const coverStyle = await cards.first().locator(".cover").evaluate((el) => {
      const cs = getComputedStyle(el);
      return { shadow: cs.boxShadow, radius: cs.borderTopLeftRadius };
    });
    expect(coverStyle.shadow).toBe("none");
    expect(coverStyle.radius).toBe("16px");
    const arc = rail.locator(".card", { hasText: "Internet Archive" });
    await expect(arc.locator(".s")).toHaveText("Catalogue gratuit d'archive.org");
    for (const c of await cards.all()) {
      const t = (await c.locator(".t").textContent())?.trim();
      const s = (await c.locator(".s").textContent())?.trim();
      expect(s).not.toBe(t);
    }
  });
});

// #507 — survol d'une carte artiste sur l'Accueil : liseré doré (--accent) sur le
// rond, comme dans Bibliothèque (.artist-card:hover .artist-cover).
test.describe("Accueil — survol carte artiste (#507)", () => {

  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/mock-sources", { data: { sources: SOURCES, health: HEALTH } });
    // context.route : le SW du PWA contourne page.route
    await page.context().route("**/api/library/artists", (route) =>
      route.fulfill({ contentType: "application/json", body: JSON.stringify([{ id: "a1", name: "2Pac", album_count: 1, cover_track_id: null }]) }));
    await page.goto("/");
  });

  test("le survol affiche le liseré accent sur le rond, sans fond ni zoom", async ({ page }) => {

    const rail = page.locator(".rail-sec", { has: page.locator("h2", { hasText: /^Artistes$/ }) });
    const card = rail.locator(".card.round").first();
    await expect(card).toBeVisible();
    const cover = card.locator(".cover");

    const accentRgb = await page.evaluate(() => {
      const hex = getComputedStyle(document.documentElement).getPropertyValue("--accent").trim();
      const n = parseInt(hex.slice(1), 16);
      return `rgb(${(n >> 16) & 255}, ${(n >> 8) & 255}, ${n & 255})`;
    });

    await card.hover();
    // poll : la transition border-color est en cours juste après le survol
    await expect.poll(
      async () => cover.evaluate((el) => getComputedStyle(el).borderColor),
      { message: "liseré --accent sur le rond au survol" },
    ).toBe(accentRgb);
    await expect.poll(
      async () => card.evaluate((el) => getComputedStyle(el).backgroundColor),
      { message: "pas de fond au survol (comme Bibliothèque)" },
    ).toBe("rgba(0, 0, 0, 0)");
    // #507 : plus de cœur en surimpression de la cover des cartes rondes —
    // inline dans la ligne de sous-titre, comme .artist-sub (Bibliothèque)
    await expect(card.locator(".cover .fav-heart")).toHaveCount(0);
    await expect(card.locator(".s .fav-heart")).toHaveCount(1);
  });
});

// #83 — Accueil : rails éditoriaux Qobuz (albums du moment, sélections de la
// rédaction, magazine à la une) quand une source Qobuz est active ; un clic
// sur une carte ouvre la section dans Parcourir.

test.describe("Accueil — rails éditoriaux Qobuz (#83)", () => {

  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/mock-sources", { data: { sources: [{ id: "mock-qobuz", name: "Qobuz", enabled: true, kind: "qobuz" }], health: {} } });
    await page.goto("/");
  });

  test("trois rails avec cartes et pochettes, et un clic ouvre la section dans Parcourir", async ({ page }) => {
    const railOf = (title: string) => page.locator(".rail-sec", { has: page.locator("h2", { hasText: title }) });

    await test.step("Given une source Qobuz active", async () => {
      await expect(railOf("Albums du moment")).toBeVisible();
      await expect(railOf("Sélections de la rédaction")).toBeVisible();
      await expect(railOf("Magazine — À la une")).toBeVisible();
    });

    await test.step("Then chaque rail affiche ses cartes avec pochette distante", async () => {
      await expect(railOf("Albums du moment").locator(".card")).toHaveCount(2);
      await expect(railOf("Sélections de la rédaction").locator(".card")).toHaveCount(2);
      await expect(railOf("Magazine — À la une").locator(".card")).toHaveCount(1);
      await expect(railOf("Albums du moment").locator(".card .cover img")).toHaveCount(2);
      // une story (non audio) a le sous-titre « Article », un album « Dossier »
      await expect(railOf("Magazine — À la une").locator(".card .s")).toContainText("Article");
      await expect(railOf("Albums du moment").locator(".card .s").first()).toContainText("Dossier");
    });

    await test.step("And un clic sur une carte ouvre l'album dans Parcourir", async () => {
      await railOf("Albums du moment").locator(".card", { hasText: "Dune (Live)" }).click();
      await expect(page.locator(".browse-row").first()).toBeVisible();
    });
  });

  test("pas de rails éditoriaux sans source Qobuz active", async ({ page }) => {
    await page.request.post("/api/__test/mock-sources", { data: { sources: [{ id: "mock-ok", name: "NAS OK", enabled: true, kind: "smb" }], health: {} } });
    await page.goto("/");
    await expect(page.locator("h2", { hasText: "Albums du moment" })).toHaveCount(0);
    await expect(page.locator("h2", { hasText: "Magazine — À la une" })).toHaveCount(0);
  });
});
