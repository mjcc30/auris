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
