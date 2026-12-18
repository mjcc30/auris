import { expect, test } from "@playwright/test";

// #186 — recherche topbar : navigation dans un dossier externe + filtre par la source active.

const SOURCES = [
  { id: "mock-local", name: "Ma musique (PC)", enabled: true, kind: "local" },
  { id: "mock-archive", name: "archive.org", enabled: true, kind: "http" },
  { id: "mock-qobuz", name: "Qobuz", enabled: true, kind: "qobuz" },
];
const HEALTH = {
  "mock-local": { source_id: "mock-local", ok: true, latency_ms: 4, bytes_read: 0, detail: "", checked_at: 0 },
  "mock-archive": { source_id: "mock-archive", ok: true, latency_ms: 30, bytes_read: 0, detail: "", checked_at: 0 },
  "mock-qobuz": { source_id: "mock-qobuz", ok: true, latency_ms: 12, bytes_read: 0, detail: "", checked_at: 0 },
};

test.describe("Recherche — sources externes (#186)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/mock-sources", { data: { sources: SOURCES, health: HEALTH } });
    await page.goto("/");
  });

  test("cliquer un dossier de « Sources externes » ouvre ce dossier dans Parcourir (pas la racine)", async ({ page }) => {
    await page.locator(".nav-item", { hasText: "Bibliothèque" }).click();
    await page.locator(".topbar-search .icon-btn").click(); // #473 : l'icône déploie la barre
    await page.locator(".topbar-search input").fill("metallica");
    await page.locator(".topbar-search input").press("Enter");

    await test.step("Given les résultats de recherche avec 2 sources externes", async () => {
      await expect(page.locator(".content h2", { hasText: "Sources externes (2)" })).toBeVisible();
      const arcRow = page.locator("tr.link", { hasText: "Ride The Lightning (Album)" });
      await expect(arcRow).toHaveCount(1);
      // #772: folder rows omit the redundant browse hint
      await expect(arcRow.locator("td.meta")).toHaveText("");
      await expect(page.locator("tr.link", { hasText: "Qobuz" })).toHaveCount(1);
    });

    await test.step("When je clique le dossier archive.org", async () => {
      await page.locator("tr.link", { hasText: "Ride The Lightning (Album)" }).click();
    });

    await test.step("Then Parcourir s'ouvre DANS le dossier : fil d'Ariane + contenu de l'album", async () => {
      await expect(page.locator(".topbar-title")).toHaveText("Parcourir");
      await expect(page.locator(".content h1")).toContainText("archive.org");
      // #317 : le dossier cible est le dernier segment du fil d'Ariane
      await expect(page.locator(".crumb .crumb-btn", { hasText: "Ride The Lightning (Album) (1984) [FLAC]" })).toHaveCount(1);
      await expect(page.locator(".crumb .crumb-btn", { hasText: "archive.org" })).toHaveCount(1);
      await expect(page.locator(".content .grid .card", { hasText: "01 - Fight Fire With Fire.flac" })).toHaveCount(1);
    });
  });

  test("depuis le dossier archive ouvert, cliquer le FLAC lance sa lecture (#209)", async ({ page }) => {
    await page.locator(".nav-item", { hasText: "Bibliothèque" }).click();
    await page.locator(".topbar-search .icon-btn").click(); // #473 : l'icône déploie la barre
    await page.locator(".topbar-search input").fill("metallica");
    await page.locator(".topbar-search input").press("Enter");
    await page.locator("tr.link", { hasText: "Ride The Lightning (Album)" }).click();
    await expect(page.locator(".content .grid .card", { hasText: "01 - Fight Fire With Fire.flac" })).toHaveCount(1);

    await test.step("When je clique le fichier FLAC dans le dossier ouvert", async () => {
      await page.locator(".content .grid .card", { hasText: "01 - Fight Fire With Fire.flac" }).click();
    });

    await test.step("Then la lecture démarre sur l'URI exact du fichier", async () => {
      await expect.poll(async () => (await (await page.request.get("/api/state")).json()).status).toBe("playing");
      const st = await (await page.request.get("/api/state")).json();
      expect(st.current.uri).toContain("src://mock-archive/");
      expect(st.current.uri).toContain("01 - Fight Fire With Fire.flac");
    });
  });

  test("une recherche lancée depuis Parcourir avec une source sélectionnée est filtrée sur cette source", async ({ page }) => {
    await page.locator(".nav-item", { hasText: "Parcourir" }).click();
    await page.locator(".content .grid .card", { hasText: "archive.org" }).click();
    await expect(page.locator(".content h1")).toContainText("archive.org");

    await test.step("When je cherche « metallica » depuis Parcourir (source archive sélectionnée)", async () => {
      await page.locator(".topbar-search .icon-btn").click(); // #473
      await page.locator(".topbar-search input").fill("metallica");
      await page.locator(".topbar-search input").press("Enter");
      await expect(page.locator(".topbar-title")).toHaveText("Bibliothèque");
    });

    await test.step("Then seuls les résultats de la source archive.org apparaissent", async () => {
      await expect(page.locator(".content h2", { hasText: "Sources externes (1)" })).toBeVisible();
      await expect(page.locator("tr.link", { hasText: "Ride The Lightning (Album)" })).toHaveCount(1);
      await expect(page.locator("tr.link", { hasText: "Qobuz" })).toHaveCount(0);
      await expect(page.locator(".chip-btn", { hasText: "archive.org" })).toHaveClass(/active/);
    });
  });
});

// #473/#474 — topbar : icône recherche seule (clic = déploie la barre), visible
// seulement dans Bibliothèque / une source ouverte ; vue Recherche allégée.

test.describe("Topbar recherche — icône seule (#473) + vue Recherche allégée (#474)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/mock-sources", { data: { sources: SOURCES, health: HEALTH } });
    await page.goto("/");
  });

  test("dans Bibliothèque, un seul bouton loupe ; au clic la barre se déploie et prend le focus (#473)", async ({ page }) => {
    await page.locator(".nav-item", { hasText: "Bibliothèque" }).click();
    const ts = page.locator(".topbar-search");
    await expect(ts).toBeVisible();
    await expect(ts.locator("input")).toHaveCount(0);
    await expect(ts.locator("svg")).toHaveCount(1);
    await ts.locator(".icon-btn").click();
    await expect(ts.locator("input")).toBeVisible();
    await expect(ts.locator("input")).toBeFocused();
    await expect(ts.locator("svg")).toHaveCount(1);
  });

  test("l'icône n'apparaît que dans Bibliothèque et une source ouverte (#473)", async ({ page }) => {
    await expect(page.locator(".topbar-search")).toHaveCount(0); // Accueil
    for (const item of ["Radios", "Recherche"]) {
      await page.locator(".nav-item", { hasText: item }).click();
      await expect(page.locator(".topbar-search")).toHaveCount(0);
    }
    // Réglages : pas d'icône topbar, mais un champ de recherche dédié dans la vue
    await page.locator(".nav-item", { hasText: "Réglages" }).click();
    await expect(page.locator(".topbar-search")).toHaveCount(0);
    await expect(page.locator(".settings .input-wrap input")).toBeVisible();
    // Bibliothèque : icône présente
    await page.locator(".nav-item", { hasText: "Bibliothèque" }).click();
    await expect(page.locator(".topbar-search .icon-btn")).toBeVisible();
    // Parcourir racine « Toutes les sources » : pas d'icône
    await page.locator(".nav-item", { hasText: "Parcourir" }).click();
    await expect(page.locator(".content h1")).toContainText("Toutes les sources");
    await expect(page.locator(".topbar-search")).toHaveCount(0);
    // Source ouverte : icône de retour
    await page.locator(".content .grid .card", { hasText: "Ma musique" }).first().click();
    await expect(page.locator(".topbar-search .icon-btn")).toBeVisible();
  });

  test("vue Recherche : pas de barre topbar, pas de h1 (titre déjà dans la topbar #477), loupe dans le bouton (#474/#477)", async ({ page }) => {
    await page.locator(".nav-item", { hasText: "Recherche" }).click();
    await expect(page.locator(".topbar-search")).toHaveCount(0);
    await expect(page.locator(".topbar-title")).toHaveText("Recherche");
    await expect(page.locator(".content h1")).toHaveCount(0); // #477 : plus de h1 redondant
    await expect(page.locator(".search-hero > svg")).toHaveCount(0); // plus d'icône en tête de barre
    await expect(page.locator(".search-hero .search-go svg")).toHaveCount(1); // loupe dans le bouton icône (revue !500)
    await expect(page.locator(".search-hero svg")).toHaveCount(2); // loupe (bouton) + shuffle
  });
});

// #468 — topbar search : au focus un seul ring 2px (outline + offset) sur le
// conteneur ; plus de double cadre doré (bordure accent + outline interne -2px
// sur l'input).
test.describe("Topbar search — champ simple (#468)", () => {
  test("focus = outline 2px offset sur le conteneur, input sans outline, bordure non accent", async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.goto("/");
    await page.locator(".nav-item", { hasText: "Bibliothèque" }).click();
    await page.locator(".topbar-search .icon-btn").click(); // #473 : déploie la barre
    const ts = page.locator(".topbar-search");
    const input = ts.locator("input");
    await expect(input).toBeVisible();
    await expect(input).toBeFocused();
    const tokens = await page.evaluate(() => {
      const probe = document.createElement("div");
      document.body.appendChild(probe);
      probe.style.color = "var(--accent)";
      const accent = getComputedStyle(probe).color;
      probe.style.color = "var(--border)";
      const border = getComputedStyle(probe).color;
      probe.remove();
      return { accent, border };
    });
    const foc = await ts.evaluate((el) => {
      const cs = getComputedStyle(el);
      const ci = getComputedStyle(el.querySelector("input") as HTMLElement);
      return {
        ow: cs.outlineWidth, os: cs.outlineStyle, oc: cs.outlineColor, oo: cs.outlineOffset,
        bc: cs.borderTopColor, iow: ci.outlineWidth, ios: ci.outlineStyle,
      };
    });
    expect(foc.iow).toBe("0px");
    expect(foc.ios).toBe("none");
    expect(foc.ow).toBe("2px");
    expect(foc.os).toBe("solid");
    expect(foc.oc).toBe(tokens.accent);
    expect(parseFloat(foc.oo)).toBeGreaterThanOrEqual(2);
    expect(foc.bc).not.toBe(tokens.accent);
  });
});

// Revue PR !500 — (a) chaque champ de recherche a son propre état : la requête
// de la topbar (Bibliothèque) ne fuite pas dans le champ des Réglages et
// inversement, tout en partageant le même design (.input-wrap) ;
// (b) le champ des Réglages n'est pas rogné : au focus, le ring 2px + offset
// doit tenir dans le viewport et sous la topbar sticky (marge haute).
async function openSettingsView(page: import("@playwright/test").Page, width: number) {
  if (width <= 880) {
    await page.evaluate(() => {
      const el = [...document.querySelectorAll(".nav-item")].find((e) => e.textContent.includes("Réglages"));
      el && el.click();
    });
  } else {
    await page.locator(".nav-item", { hasText: "Réglages" }).click();
  }
  await expect(page.locator(".topbar-title")).toContainText("Réglages");
  await page.waitForSelector(".settings-search input");
}

async function expectSettingsFieldNotCropped(page: import("@playwright/test").Page) {
  const m = await page.evaluate(() => {
    const f = document.querySelector(".settings-search") as HTMLElement;
    const tb = document.querySelector(".topbar") as HTMLElement;
    const fb = f.getBoundingClientRect();
    const tbb = tb.getBoundingClientRect();
    const cs = getComputedStyle(f);
    return {
      fy: fb.y, fx: fb.x, fRight: fb.right, fw: fb.width, tbBottom: tbb.bottom,
      oo: parseFloat(cs.outlineOffset), ow: parseFloat(cs.outlineWidth),
      innerW: window.innerWidth, scrollW: document.documentElement.scrollWidth,
    };
  });
  expect(m.scrollW).toBeLessThanOrEqual(m.innerW); // pas de débordement horizontal
  expect(m.fw).toBeLessThanOrEqual(360); // barre pas trop large (max-width 360px)
  expect(m.fx - m.oo - m.ow).toBeGreaterThanOrEqual(0); // ring gauche dans le viewport
  expect(m.fRight + m.oo + m.ow).toBeLessThanOrEqual(m.innerW); // ring droit dans le viewport
  // ring haut dégagé de la topbar sticky (sinon rogné derrière, z-index 10)
  expect(m.fy - m.oo - m.ow).toBeGreaterThanOrEqual(m.tbBottom);
}

test.describe("Champs de recherche indépendants + champ Réglages non rogné (revue !500)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/mock-sources", { data: { sources: SOURCES, health: HEALTH } });
    await page.goto("/");
  });

  test("la requête topbar ne fuite pas dans les Réglages, et inversement", async ({ page }) => {
    // topbar Bibliothèque : taper « metallica »
    await page.locator(".nav-item", { hasText: "Bibliothèque" }).click();
    await page.locator(".topbar-search .icon-btn").click();
    const tsInput = page.locator(".topbar-search input");
    await tsInput.fill("metallica");
    // aller dans les Réglages : son champ dédié est vide (état indépendant)
    await openSettingsView(page, 1440);
    const setInput = page.locator(".settings-search input");
    await expect(setInput).toBeVisible();
    await expect(setInput).toHaveValue("");
    // taper dans les Réglages : filtre local, ne touche pas la topbar
    await setInput.fill("dsp");
    await expect(setInput).toHaveValue("dsp");
    // retour Bibliothèque : la topbar a toujours SON état, pas « dsp »
    await page.locator(".nav-item", { hasText: "Bibliothèque" }).click();
    if (!(await tsInput.isVisible())) await page.locator(".topbar-search > button.icon-btn").click();
    await expect(tsInput).toHaveValue("metallica");
  });

  test("champ Réglages au focus : ring 2px non rogné — PC 1440×900", async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    await openSettingsView(page, 1440);
    await page.locator(".settings-search input").click();
    await expectSettingsFieldNotCropped(page);
  });

  test("champ Réglages au focus : ring 2px non rogné — mobile 412×915", async ({ page }) => {
    await page.setViewportSize({ width: 412, height: 915 });
    await openSettingsView(page, 412);
    await page.locator(".settings-search input").click();
    await expectSettingsFieldNotCropped(page);
  });
});
// Revue !503 — chips de sources : au survol le texte reste visible (plus de
// doré-sur-doré), et le contour doré n'apparaît que sur le chip sélectionné.
test.describe("Recherche — chips : survol lisible, contour doré uniquement si actif (revue !503)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/mock-sources", { data: { sources: SOURCES, health: HEALTH } });
    await page.goto("/");
    await page.locator(".nav-item", { hasText: "Recherche" }).click();
    await page.waitForSelector(".chip-btn");
  });

  test("chip actif (« Toutes les sources ») : fond transparent, contour accent, stable au survol", async ({ page }) => {
    const chip = page.locator(".chip-btn", { hasText: "Toutes les sources" });
    await expect(chip).toHaveClass(/active/);
    const read = () => chip.evaluate((el) => { const c = getComputedStyle(el); return { bg: c.backgroundColor, border: c.borderColor, color: c.color }; });
    const before = await read();
    expect(before.bg, "fond transparent quand actif").toBe("rgba(0, 0, 0, 0)");
    expect(before.border, "contour doré (accent) quand actif").toBe(before.color);
    await chip.hover();
    const after = await read();
    expect(after.color, "texte toujours visible au survol").toBe(before.color);
    expect(after.bg, "fond toujours transparent au survol").toBe(before.bg);
    expect(after.border, "contour doré conservé au survol").toBe(before.border);
    expect((await chip.textContent())!.trim()).toBe("Toutes les sources");
  });

  test("chip inactif au survol : texte lisible, pas de contour doré", async ({ page }) => {
    const chip = page.locator(".chip-btn", { hasText: "Ma musique (PC)" });
    await expect(chip).not.toHaveClass(/active/);
    const read = () => chip.evaluate((el) => { const c = getComputedStyle(el); return { border: c.borderColor, color: c.color }; });
    const before = await read();
    await chip.hover();
    const after = await read();
    const textColor = await page.evaluate(() => getComputedStyle(document.body).color);
    expect(after.color, "texte visible au survol (var(--text))").toBe(textColor);
    expect(after.border, "pas de contour doré au survol").toBe(before.border);
  });
});
