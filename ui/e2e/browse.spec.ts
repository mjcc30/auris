import { expect, test } from "@playwright/test";

// #160 — Parcourir sans source sélectionnée = racine « Toutes les sources ».

const SOURCES = [
  { id: "mock-local", name: "Ma musique (PC)", enabled: true, kind: "local" },
  { id: "mock-nas", name: "NAS — FLAC", enabled: true, kind: "smb", host: "192.168.1.10" },
  { id: "mock-jam", name: "Jamendo", enabled: false, kind: "jamendo" },
];
const HEALTH = {
  "mock-local": { source_id: "mock-local", ok: true, latency_ms: 4, bytes_read: 0, detail: "", checked_at: 0 },
  "mock-nas": { source_id: "mock-nas", ok: false, latency_ms: null, bytes_read: null, detail: "hôte injoignable 192.168.1.10:445", checked_at: 0 },
};

test.describe("Parcourir — racine « Toutes les sources » (#160)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/mock-sources", { data: { sources: SOURCES, health: HEALTH } });
    await page.goto("/");
  });

  test("sans source sélectionnée, Parcourir liste les sources actives avec leur santé", async ({ page }) => {
    await test.step("When j'ouvre Parcourir depuis la sidebar", async () => {
      await page.locator(".nav-item", { hasText: "Parcourir" }).click();
      await expect(page.locator(".topbar-title")).toContainText("Parcourir");
    });

    await test.step("Then la racine affiche « Toutes les sources » avec les 2 sources actives (la désactivée est masquée)", async () => {
      await expect(page.locator(".content h1")).toContainText("Toutes les sources");
      const cards = page.locator(".content .grid .card");
      await expect(cards).toHaveCount(2);
      await expect(cards.nth(0)).toContainText("Ma musique (PC)");
      await expect(cards.nth(1)).toContainText("NAS — FLAC");
    });

    await test.step("And la pastille de santé HS du NAS est rouge", async () => {
      await expect(page.locator(".content .grid .card", { hasText: "NAS — FLAC" }).locator(".dot.down")).toHaveCount(1);
      await expect(page.locator(".content .grid .card", { hasText: "Ma musique (PC)" }).locator(".dot.on")).toHaveCount(1);
    });
  });

  test("cliquer une source navigue dans son arborescence, et le fil d'Ariane revient à « Toutes les sources »", async ({ page }) => {
    await page.locator(".nav-item", { hasText: "Parcourir" }).click();
    await page.locator(".content .grid .card", { hasText: "NAS — FLAC" }).click();
    await expect(page.locator(".content h1")).toContainText("NAS — FLAC");
    await expect(page.locator(".content .grid .card")).toHaveCount(1);

    await page.locator(".content .grid .card", { hasText: "flac" }).click();
    // #317 : le h1 garde le nom de la source, le chemin est dans le fil d'Ariane
    await expect(page.locator(".content h1")).toContainText("NAS — FLAC");
    await expect(page.locator(".crumb .crumb-btn:text-is('flac')")).toHaveCount(1);

    await test.step("When je remonte à « Toutes les sources » via le fil d'Ariane", async () => {
      // #475 : le crumb racine est l'icône home seule, adressé par aria-label
      await page.locator('.crumb .crumb-btn[aria-label="Toutes les sources"]').click();
      await expect(page.locator(".content h1")).toContainText("Toutes les sources");
      await expect(page.locator(".content .grid .card")).toHaveCount(2);
    });
  });
});

test.describe("Parcourir — fil d'Ariane lisible et sélecteur de vue (#167)", () => {

  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/mock-sources", { data: { sources: SOURCES, health: HEALTH } });
    await page.goto("/");
    await page.locator(".nav-item", { hasText: "Parcourir" }).click();
    await expect(page.locator(".content h1")).toContainText("Toutes les sources");
  });

  test("à la racine : un seul bouton « Toutes les sources », pas de flèche ←/🏠 parasite", async ({ page }) => {

    await test.step("Then le fil ne contient que le bouton racine", async () => {
      await expect(page.locator(".crumb .crumb-btn")).toHaveCount(1);
      // #475 : le bouton racine existe toujours, labellisé via aria-label (icône home seule)
      await expect(page.locator(".crumb .crumb-btn").first()).toHaveAttribute("aria-label", "Toutes les sources");
    });
  });

  test("dans une source : fil « Toutes les sources › <source> › dossier » sans bouton ← (#317)", async ({ page }) => {

    await test.step("When j'entre dans une source", async () => {
      await page.locator(".content .grid .card", { hasText: "NAS — FLAC" }).click();
      await expect(page.locator(".content h1")).toContainText("NAS — FLAC");
    });

    await test.step("Then le fil affiche « Toutes les sources › NAS — FLAC » (source active, racine cliquable)", async () => {
      await expect(page.locator(".crumb .crumb-btn")).toHaveCount(2);
      await expect(page.locator(".crumb .crumb-sep").first()).toHaveText("›");
      await expect(page.locator('.crumb .crumb-btn[aria-label="Toutes les sources"]')).toBeEnabled();
      await expect(page.locator(".crumb .crumb-btn", { hasText: "NAS — FLAC" })).toBeDisabled();
      // #317 : plus de bouton « Dossier précédent » / icône 🏠 au milieu du fil
      await expect(page.locator('.crumb .crumb-btn[title="Dossier précédent"]')).toHaveCount(0);
    });

    await test.step("When j'entre dans « flac » puis reviens via le crumb de la source", async () => {
      await page.locator(".content .grid .card", { hasText: "flac" }).click();
      await expect(page.locator(".crumb .crumb-btn")).toHaveCount(3);
      await expect(page.locator(".crumb .crumb-btn:text-is('flac')")).toBeDisabled();
      await page.locator(".crumb .crumb-btn", { hasText: "NAS — FLAC" }).click();
      await expect(page.locator(".content h1")).toContainText("NAS — FLAC");
      await expect(page.locator(".crumb .crumb-btn:text-is('flac')")).toHaveCount(0);
    });
  });

  test("badge format/qualité sur les tuiles audio, en grille et en liste (#168)", async ({ page }) => {
    await page.locator(".content .grid .card", { hasText: "Ma musique (PC)" }).click();
    await expect(page.locator(".content h1")).toContainText("Ma musique (PC)");

    await test.step("Then en grille, la tuile audio porte le badge format sur la pochette", async () => {
      const card = page.locator(".content .grid .card", { hasText: "Morceau Un.flac" });
      await expect(card.locator(".cover .fmt-badge")).toHaveText("flac · 44.1k · 16b · 2ch");
      // un dossier n'a pas de badge format
      await expect(page.locator(".content .grid .card", { hasText: "musique" }).locator(".fmt-badge")).toHaveCount(0);
    });

    await test.step("And en liste, le badge format est dans la colonne meta", async () => {
      await page.locator('.seg-btn[title="Liste"]').click();
      const row = page.locator(".browse-row", { hasText: "Morceau Un.flac" });
      await expect(row.locator(".fmt-badge")).toHaveText("flac · 44.1k · 16b · 2ch");
      // un dossier n'a pas de badge
      await expect(page.locator(".browse-row", { hasText: "musique" }).locator(".fmt-badge")).toHaveCount(0);
    });

    await test.step("And un fichier haute résolution affiche sa qualité", async () => {
      await page.locator(".content .grid .card, .browse-row", { hasText: "musique" }).first().click();
      await expect(page.locator(".browse-row", { hasText: "Morceau Deux.flac" }).locator(".fmt-badge")).toHaveText("flac · 96.0k · 24b · 2ch");
    });
  });

  test("le sélecteur grille/liste a son état actif sur le bouton cliqué", async ({ page }) => {

    await test.step("Given la grille active par défaut", async () => {
      await expect(page.locator('.seg-btn[title="Grille"]')).toHaveClass(/active/);
      await expect(page.locator('.seg-btn[title="Liste"]')).not.toHaveClass(/active/);
    });

    await test.step("When je clique « Liste »", async () => {
      await page.locator('.seg-btn[title="Liste"]').click();
    });

    await test.step("Then « Liste » devient actif et « Grille » non", async () => {
      await expect(page.locator('.seg-btn[title="Liste"]')).toHaveClass(/active/);
      await expect(page.locator('.seg-btn[title="Grille"]')).not.toHaveClass(/active/);
    });
  });
});

test.describe("Parcourir — supprimer un enregistrement radio (#184)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/mock-sources", { data: { sources: SOURCES, health: HEALTH } });
    await page.goto("/");
    await page.locator(".nav-item", { hasText: "Parcourir" }).click();
    await page.locator(".content .grid .card", { hasText: "Ma musique (PC)" }).click();
    await expect(page.locator(".content h1")).toContainText("Ma musique (PC)");
  });

  test("le menu d'un fichier sous « Enregistrements radio » propose « Supprimer l'enregistrement »", async ({ page }) => {
    await page.locator(".content .grid .card", { hasText: "Enregistrements radio" }).click();
    await page.locator(".content .grid .card", { hasText: "Radio Test" }).click();
    await expect(page.locator(".content .grid .card")).toHaveCount(2);

    await test.step("When j'ouvre le menu contextuel du premier enregistrement", async () => {
      await page.locator(".content .grid .card", { hasText: "Artiste - Titre 1.mp3" }).locator(".card-menu").click();
      await expect(page.locator(".ctx-menu")).toBeVisible();
    });

    await test.step("Then l'entrée « Supprimer l'enregistrement » est présente", async () => {
      await expect(page.locator(".ctx-item", { hasText: "Supprimer l'enregistrement" })).toHaveCount(1);
    });

    await test.step("When je la clique et que je confirme la boîte de dialogue", async () => {
      page.on("dialog", (d) => d.accept());
      await page.locator(".ctx-item", { hasText: "Supprimer l'enregistrement" }).click();
    });

    await test.step("Then un toast confirme et la tuile disparaît de la liste", async () => {
      await expect(page.locator(".toast")).toContainText("Enregistrement supprimé");
      await expect(page.locator(".content .grid .card", { hasText: "Artiste - Titre 1.mp3" })).toHaveCount(0);
      await expect(page.locator(".content .grid .card", { hasText: "Artiste - Titre 2.mp3" })).toHaveCount(1);
    });
  });

  test("un fichier local hors de « Enregistrements radio » propose « Supprimer le fichier » (#208)", async ({ page }) => {
    await page.locator(".content .grid .card", { hasText: "Morceau Un.flac" }).locator(".card-menu").click();
    await expect(page.locator(".ctx-menu")).toBeVisible();

    await test.step("Then l'entrée « Supprimer le fichier » est présente (et pas « Supprimer l'enregistrement »)", async () => {
      await expect(page.locator(".ctx-item", { hasText: "Supprimer le fichier" })).toHaveCount(1);
      await expect(page.locator(".ctx-item", { hasText: "Supprimer l'enregistrement" })).toHaveCount(0);
    });

    await test.step("When je la clique et que je confirme", async () => {
      page.on("dialog", (d) => d.accept());
      await page.locator(".ctx-item", { hasText: "Supprimer le fichier" }).click();
    });

    await test.step("Then le fichier est supprimé (API + disparition de la liste)", async () => {
      await expect(page.locator(".toast")).toContainText("Fichier supprimé");
      await expect(page.locator(".content .grid .card", { hasText: "Morceau Un.flac" })).toHaveCount(0);
    });
  });

  test("un fichier d'une source non locale (archive) n'a pas l'entrée supprimer (#208)", async ({ page }) => {
    await page.request.post("/api/__test/mock-sources", { data: { sources: [...SOURCES, { id: "mock-archive", name: "archive.org", enabled: true, kind: "http" }], health: HEALTH } });
    await page.reload();
    await page.locator(".nav-item", { hasText: "Parcourir" }).click();
    await page.locator(".content .grid .card", { hasText: "archive.org" }).click();
    await page.locator(".content .grid .card", { hasText: "Ride The Lightning" }).click();
    await page.locator(".content .grid .card", { hasText: "01 - Fight Fire With Fire.flac" }).locator(".card-menu").click();
    await expect(page.locator(".ctx-menu")).toBeVisible();
    await expect(page.locator(".ctx-item", { hasText: "Supprimer" })).toHaveCount(0);
  });
});

// #152 — Archives .zip : dossier virtuel dans Parcourir (membres listés,
// sous-dossiers, lecture d'un membre) + « Extraire ici… » du menu contextuel.

test.describe("Parcourir — archives .zip (#152)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/mock-sources", { data: { sources: SOURCES, health: HEALTH } });
    await page.goto("/");
    await page.locator(".nav-item", { hasText: "Parcourir" }).click();
    await page.locator(".content .grid .card", { hasText: "Ma musique (PC)" }).click();
    await page.locator(".content .grid .card", { hasText: "musique" }).click();
  });

  test("l'archive est un dossier virtuel : badge ZIP, membres listés, lecture d'un membre", async ({ page }) => {
    const zip = page.locator(".content .grid .card", { hasText: "album.zip" });
    await expect(zip).toBeVisible();
    await expect(zip.locator(".s")).toContainText("ZIP");

    await test.step("When j'entre dans l'archive", async () => {
      await zip.click();
    });

    await test.step("Then les membres sont listés (dossier CD2 + fichiers audio)", async () => {
      await expect(page.locator(".content .grid .card", { hasText: "CD2" })).toBeVisible();
      await expect(page.locator(".content .grid .card", { hasText: "01 - Song.dsf" })).toBeVisible();
      await expect(page.locator(".content .grid .card", { hasText: "02 - Song.flac" })).toBeVisible();
    });

    await test.step("And le sous-dossier virtuel CD2 liste son membre", async () => {
      await page.locator(".content .grid .card", { hasText: "CD2" }).click();
      await expect(page.locator(".content .grid .card", { hasText: "03 - Live.dsf" })).toBeVisible();
    });

    await test.step("And cliquer un membre lance sa lecture", async () => {
      await page.locator(".content .grid .card", { hasText: "03 - Live.dsf" }).click();
      await expect(page.locator("footer.player .meta .title")).toContainText("03 - Live.dsf");
    });
  });

  test("« Extraire ici… » du menu contextuel extrait l'archive à côté du .zip", async ({ page }) => {
    const zip = page.locator(".content .grid .card", { hasText: "album.zip" });
    await zip.locator(".card-menu").click();
    await expect(page.locator(".ctx-menu")).toBeVisible();

    await test.step("When je clique « Extraire ici… »", async () => {
      await page.locator(".ctx-item", { hasText: "Extraire ici…" }).click();
    });

    await test.step("Then un toast confirme et le dossier « album » apparaît dans le listing", async () => {
      await expect(page.locator(".toast")).toContainText("Archive extraite");
      await expect(page.locator('.content .grid .card .t:text-is("album")')).toBeVisible();
    });
  });
});


test.describe("Parcourir — tuiles source sans débordement (#467)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/mock-sources", { data: { sources: SOURCES, health: HEALTH } });
    await page.goto("/");
    await page.locator(".nav-item", { hasText: "Parcourir" }).click();
    await expect(page.locator(".content h1")).toContainText("Toutes les sources");
  });

  test("le bouton « ... » et la pastille restent strictement dans la tuile, même au survol", async ({ page }) => {
    const cards = page.locator(".content .grid .card");
    await expect(cards).toHaveCount(2);

    await test.step("Then chaque tuile contient son menu et sa pastille (aucun débordement)", async () => {
      const n = await cards.count();
      for (let i = 0; i < n; i++) {
        const card = cards.nth(i);
        const cb = await card.boundingBox();
        expect(cb, "card boundingBox").toBeTruthy();
        const rect = { left: cb!.x, top: cb!.y, right: cb!.x + cb!.width, bottom: cb!.y + cb!.height };
        const boxes: Record<string, { left: number; top: number; right: number; bottom: number }> = {};
        for (const sel of [".card-menu", ".dot"]) {
          const el = card.locator(sel);
          if (!(await el.count())) continue;
          const b = await el.boundingBox();
          expect(b, `${sel} boundingBox tuile ${i}`).toBeTruthy();
          boxes[sel] = { left: b!.x, top: b!.y, right: b!.x + b!.width, bottom: b!.y + b!.height };
          expect(boxes[sel].left, `${sel} dépasse à gauche tuile ${i}`).toBeGreaterThanOrEqual(rect.left - 0.5);
          expect(boxes[sel].top, `${sel} dépasse en haut tuile ${i}`).toBeGreaterThanOrEqual(rect.top - 0.5);
          expect(boxes[sel].right, `${sel} dépasse à droite tuile ${i}`).toBeLessThanOrEqual(rect.right + 0.5);
          expect(boxes[sel].bottom, `${sel} dépasse en bas tuile ${i}`).toBeLessThanOrEqual(rect.bottom + 0.5);
        }
        // #467 : la pastille et le menu « ... » ne se chevauchent pas
        if (boxes[".dot"] && boxes[".card-menu"]) {
          const d = boxes[".dot"], m = boxes[".card-menu"];
          const overlap = d.left < m.right && m.left < d.right && d.top < m.bottom && m.top < d.bottom;
          expect(overlap, `pastille et menu se chevauchent tuile ${i}`).toBe(false);
        }
      }
    });

    await test.step("When je survole la tuile « musique » (pastille lente)", async () => {
      await cards.nth(1).hover();
      await expect(cards.nth(1).locator(".card-menu")).toBeVisible();
    });

    await test.step("Then le menu révélé reste contenu dans la tuile", async () => {
      const cb = await cards.nth(1).boundingBox();
      const mb = await cards.nth(1).locator(".card-menu").boundingBox();
      expect(mb!.x + mb!.width).toBeLessThanOrEqual(cb!.x + cb!.width + 0.5);
      expect(mb!.y).toBeGreaterThanOrEqual(cb!.y - 0.5);
    });
  });

  test("le texte de la tuile n'est pas rogné par le bord arrondi (#467)", async ({ page }) => {
    const cards = page.locator(".content .grid .card");
    const n = await cards.count();
    for (let i = 0; i < n; i++) {
      const card = cards.nth(i);
      // aucun débordement vertical de la carte (overflow:hidden sinon)
      const m = await card.evaluate((el) => {
        const c = el as HTMLElement;
        const s = c.querySelector(".s") as HTMLElement | null;
        const t = c.querySelector(".t") as HTMLElement | null;
        const cr = c.getBoundingClientRect();
        return {
          scrollH: c.scrollHeight, clientH: c.clientHeight,
          tBottom: t ? t.getBoundingClientRect().bottom : 0,
          sBottom: s ? s.getBoundingClientRect().bottom : 0,
          cardBottom: cr.bottom,
        };
      });
      expect(m.scrollH, `contenu rogné verticalement tuile ${i}`).toBeLessThanOrEqual(m.clientH + 0.5);
      // marge d'au moins 8px sous le sous-titre : le coin arrondi ne doit pas rogner le texte
      expect(m.cardBottom - m.sBottom, `sous-titre rogné tuile ${i}`).toBeGreaterThanOrEqual(8);
      expect(m.cardBottom - m.tBottom, `titre rogné tuile ${i}`).toBeGreaterThanOrEqual(8);
    }
  });
});

// #475 — le crumb racine affiche l'icône home SEULE (plus de texte
// « Toutes les sources » redondant) ; tooltip title + aria-label conservés.
test.describe("Parcourir — fil d'Ariane racine en icône seule (#475)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/mock-sources", { data: { sources: SOURCES, health: HEALTH } });
    await page.goto("/");
    await page.locator(".nav-item", { hasText: "Parcourir" }).click();
    await page.waitForSelector(".content .grid .card");
  });

  test("à la racine, le crumb actif est l'icône home seule, avec title et aria-label « Toutes les sources »", async ({ page }) => {
    const btn = page.locator(".crumb .crumb-btn").first();
    await expect(page.locator(".crumb .crumb-btn")).toHaveCount(1);
    // icône seule : aucun texte dans le bouton
    expect((await btn.textContent())!.trim(), "pas de texte « Toutes les sources » dans le crumb racine").toBe("");
    await expect(btn.locator("svg")).toHaveCount(1);
    await expect(btn).toHaveAttribute("title", "Toutes les sources");
    await expect(btn).toHaveAttribute("aria-label", "Toutes les sources");
    await expect(btn).toBeDisabled(); // actif à la racine
  });

  test("dans une source : « 🏠 › NAS — FLAC › flac » — la racine n'a plus de texte", async ({ page }) => {
    await page.locator(".content .grid .card", { hasText: "NAS — FLAC" }).click();
    await expect(page.locator(".content h1")).toContainText("NAS — FLAC");
    await page.locator(".content .grid .card", { hasText: "flac" }).click();
    await expect(page.locator(".crumb .crumb-btn")).toHaveCount(3);

    const root = page.locator(".crumb .crumb-btn").first();
    expect((await root.textContent())!.trim(), "crumb racine = icône seule").toBe("");
    await expect(root).toHaveAttribute("aria-label", "Toutes les sources");
    await expect(root.locator("svg")).toHaveCount(1);
    // les autres crumbs gardent leur texte
    await expect(page.locator(".crumb .crumb-btn").nth(1)).toContainText("NAS — FLAC");
    await expect(page.locator(".crumb .crumb-btn").nth(2)).toContainText("flac");
    // navigation : le crumb racine (icône seule) ramène bien à la racine
    await root.click();
    await expect(page.locator(".content h1")).toContainText("Toutes les sources");
    await expect(page.locator(".crumb .crumb-btn")).toHaveCount(1);
  });
});
// #469 — tuiles Parcourir : grille dense, ratio 1:1, icône proportionnée,
// survol = fond subtil uniquement (comme Bibliothèque), sans bulle tooltip.
test.describe("Parcourir — tuiles proportionnées et survol subtil (#469)", () => {
  test.use({ viewport: { width: 1440, height: 900 } });

  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/mock-sources", { data: { sources: [
      { id: "mock-local", name: "Ma musique (PC)", enabled: true, kind: "local" },
      { id: "mock-archive", name: "archive.org", enabled: true, kind: "http" },
    ], health: {} } });
    await page.goto("/");
    await page.locator(".nav-item", { hasText: "Parcourir" }).click();
    await page.waitForSelector(".content .grid .card");
  });

  test("la grille racine est dense (>= 6 colonnes à 1440px) et chaque cover garde un ratio 1:1", async ({ page }) => {
    const cols = await page.locator(".content .grid").first().evaluate((el) =>
      getComputedStyle(el).gridTemplateColumns.split(" ").filter(Boolean).length);
    expect(cols, "colonnes à 1440px").toBeGreaterThanOrEqual(6);

    const cards = page.locator(".content .grid .card");
    const n = await cards.count();
    expect(n).toBeGreaterThanOrEqual(2);
    for (let i = 0; i < n; i++) {
      const ar = await cards.nth(i).locator(".cover").evaluate((el) => getComputedStyle(el).aspectRatio);
      expect(["1", "1 / 1"], `ratio cover tuile ${i}`).toContain(ar);
    }
  });

  test("dans une source : icônes <= 40px centrées, nom long clampé, survol = fond subtil sans bulle", async ({ page }) => {
    await page.locator(".content .grid .card", { hasText: "archive.org" }).click();
    await expect(page.locator(".content h1")).toContainText("archive.org");
    await page.waitForSelector('.content .grid .card:has-text("Metallica")');

    const cards = page.locator(".content .grid .card");
    const n = await cards.count();
    expect(n).toBeGreaterThanOrEqual(1);
    for (let i = 0; i < n; i++) {
      const card = cards.nth(i);
      const cover = await card.locator(".cover").boundingBox();
      const ico = await card.locator(".cover svg").boundingBox();
      expect(ico, `icône tuile ${i}`).toBeTruthy();
      expect(ico!.width, `icône trop grande tuile ${i}`).toBeLessThanOrEqual(40);
      expect(Math.abs(ico!.x + ico!.width / 2 - (cover!.x + cover!.width / 2)), `icône non centrée X tuile ${i}`).toBeLessThanOrEqual(4);
    }

    // nom long tronqué en ellipsis, sans bulle au survol (le nom est déjà sous la tuile)
    const card = page.locator(".content .grid .card", { hasText: "Metallica" }).first();
    const tEl = card.locator(".t");
    expect(await card.getAttribute("data-tip"), "plus de data-tip bulle sur la carte").toBeNull();
    expect(await tEl.getAttribute("title"), "pas de tooltip natif qui chevauche les voisines").toBeNull();
    const trunc = await tEl.evaluate((el) => ({ sw: el.scrollWidth, cw: el.clientWidth }));
    expect(trunc.sw, "titre tronqué en ellipsis").toBeGreaterThan(trunc.cw);

    const bgBefore = await card.evaluate((el) => getComputedStyle(el).backgroundColor);
    await card.hover();
    const st = await card.evaluate((el) => ({ after: getComputedStyle(el, "::after").content }));
    expect(st.after, "pas de bulle ::after au survol").toBe("none");
    // transition background var(--dur-fast) : on attend la fin avant de lire le fond
    await expect.poll(async () => await card.evaluate((el) => getComputedStyle(el).backgroundColor), {
      timeout: 3000, message: "survol = fond subtil uniquement (comme Bibliothèque)",
    }).not.toBe(bgBefore);
  });
});

// #507 — recliquer une card dont l'uri est déjà dans le chemin ne doit pas
// empiler le segment dans le fil d'Ariane (… › Pistes › Pistes › Pistes).
// Repro fidèle : une source dégradée renvoie la même racine pour tout chemin,
// donc la card cliquée reste affichée après être entrée.
test.describe("Parcourir — anti-doublon du fil d'Ariane (#507)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/mock-sources", { data: { sources: SOURCES, health: HEALTH } });
    await page.goto("/");
    await page.locator(".nav-item", { hasText: "Parcourir" }).click();
    await page.waitForSelector(".content .grid .card");
  });

  test("deux clics sur une card dont l'uri est déjà dans le chemin = un seul crumb", async ({ page }) => {
    // listing de src://mock-nas/flac/ = un dossier « flac » qui pointe sur lui-même
    // context.route : le SW du PWA contourne page.route
    await page.context().route("**/api/browse*", async (route) => {
      const u = new URL(route.request().url());
      // ne pas intercepter /api/browse/cover (même préfixe) : laisser passer
      if (u.pathname === "/api/browse" && (u.searchParams.get("uri") ?? "") === "src://mock-nas/flac/") {
        return route.fulfill({ contentType: "application/json", body: JSON.stringify([
          { name: "flac", uri: "src://mock-nas/flac/", is_dir: true, size: null, format: null, is_audio: false },
        ]) });
      }
      return route.continue();
    });
    await page.locator(".content .grid .card", { hasText: "NAS — FLAC" }).click();
    await expect(page.locator(".crumb .crumb-btn", { hasText: "NAS — FLAC" })).toHaveCount(1);
    const flac = page.locator(".content .grid .card", { hasText: "flac" });
    await flac.click(); // entre dans src://mock-nas/flac/
    await expect(page.locator(".crumb .crumb-btn:text-is('flac')")).toHaveCount(1);
    // dispatchEvent : attend l'attachment, pas la stabilité (la card est ré-attachée à chaque refetch)
    await flac.dispatchEvent("click"); // la card « flac » est toujours listée : le clic est ignoré
    await expect(page.locator(".crumb .crumb-btn")).toHaveCount(3); // home + source + flac
    await expect(page.locator(".crumb .crumb-btn:text-is('flac')")).toHaveCount(1);
  });
});

// #514 — source Tidal : arborescence façon web player (Accueil / Explorer / Ma collection)
test.describe("Parcourir — source Tidal : parité tidal.com (#514)", () => {
  const TIDAL_SRC = [{ id: "mock-tidal", name: "Tidal", enabled: true, kind: "tidal", quality: "lossless" }];

  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/mock-sources", { data: { sources: TIDAL_SRC, health: {} } });
    await page.goto("/");
    await page.locator(".nav-item", { hasText: "Parcourir" }).click();
    await expect(page.locator(".topbar-title")).toContainText("Parcourir");
  });

  test("la racine Tidal liste Accueil / Explorer / Ma collection", async ({ page }) => {
    await page.locator(".content .grid .card", { hasText: "Tidal" }).click();
    await expect(page.locator(".content h1")).toContainText("Tidal");
    const cards = page.locator(".content .grid .card");
    for (const name of ["Accueil", "Explorer", "Ma collection"]) {
      await expect(cards.filter({ hasText: name }).first()).toBeVisible();
    }
  });

  test("Accueil liste le feed aplati et l'entrée Activité", async ({ page }) => {
    await page.locator(".content .grid .card", { hasText: "Tidal" }).click();
    await page.locator(".content .grid .card", { hasText: "Accueil" }).first().click();
    const cards = page.locator(".content .grid .card");
    await expect(cards.filter({ hasText: "Activité" }).first()).toBeVisible();
    await expect(cards.filter({ hasText: "Song A" }).first()).toBeVisible();
    await expect(cards.filter({ hasText: "Album A" }).first()).toBeVisible();
    await expect(cards.filter({ hasText: "Mix du vendredi" }).first()).toBeVisible();
    // le fil d'activité liste l'album partagé
    await cards.filter({ hasText: "Activité" }).first().click();
    await expect(page.locator(".content .grid .card", { hasText: "A very chilly christmas" })).toHaveCount(1);
  });

  test("Explorer liste les sections dont Top, et Top liste pistes/album/artiste/playlist", async ({ page }) => {
    await page.locator(".content .grid .card", { hasText: "Tidal" }).click();
    await page.locator(".content .grid .card", { hasText: "Explorer" }).first().click();
    let cards = page.locator(".content .grid .card");
    for (const name of ["Top", "Nouveautés", "Toutes les vidéos", "Mix", "Hi-Res"]) {
      await expect(cards.filter({ hasText: name }).first()).toBeVisible();
    }
    await cards.filter({ hasText: "Top" }).first().click();
    cards = page.locator(".content .grid .card");
    await expect(cards.filter({ hasText: "Song A" })).toHaveCount(1);
    await expect(cards.filter({ hasText: "Song B" })).toHaveCount(1);
    await expect(cards.filter({ hasText: "Album A" })).toHaveCount(1);
    await expect(cards.filter({ hasText: "Artiste H" })).toHaveCount(1);
    await expect(cards.filter({ hasText: "Mix du vendredi" })).toHaveCount(1);
    // la piste Hi-Res porte son badge de format 24/192
    await expect(cards.filter({ hasText: "Song B" }).locator(".fmt-badge")).toHaveText("flac · 192.0k · 24b · 2ch");
  });

  test("Ma collection liste Vidéos/Mixes/Playlists avec dossiers", async ({ page }) => {
    await page.locator(".content .grid .card", { hasText: "Tidal" }).click();
    await page.locator(".content .grid .card", { hasText: "Ma collection" }).first().click();
    let cards = page.locator(".content .grid .card");
    for (const name of ["Albums", "Artistes", "Pistes", "Vidéos", "Mixes", "Playlists"]) {
      await expect(cards.filter({ hasText: name }).first()).toBeVisible();
    }
    // vidéos favorites (non lisibles, lecteur audio)
    await cards.filter({ hasText: "Vidéos" }).first().click();
    await expect(page.locator(".content .grid .card", { hasText: "Clip A" })).toHaveCount(1);
    // retour à Ma collection via le fil d'Ariane
    await page.locator(".crumb .crumb-btn", { hasText: "Ma collection" }).click();
    // mixes favoris
    await page.locator(".content .grid .card", { hasText: "Mixes" }).first().click();
    await expect(page.locator(".content .grid .card", { hasText: "Daily Mix 1" })).toHaveCount(1);
    await page.locator(".crumb .crumb-btn", { hasText: "Ma collection" }).click();
    // playlists + dossier
    await page.locator(".content .grid .card", { hasText: "Playlists" }).first().click();
    cards = page.locator(".content .grid .card");
    await expect(cards.filter({ hasText: "Mix du vendredi" }).first()).toBeVisible();
    await expect(cards.filter({ hasText: "Dossier 9" }).first()).toBeVisible();
    await cards.filter({ hasText: "Dossier 9" }).first().click();
    await expect(page.locator(".content .grid .card", { hasText: "Playlist publique" })).toHaveCount(1);
  });
});


// #552 — Filtre de format (chips FLAC/MP3/DSF-DFF) sur un item archive.org
// dans Parcourir : la liste est re-demandée avec `?format=…` sur l'URI.
test.describe("Parcourir — filtre de format d'un item archive.org (#552)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/mock-sources", { data: { sources: [...SOURCES, { id: "mock-arch2", name: "archive.org", enabled: true, kind: "archive" }], health: { ...HEALTH, "mock-arch2": { source_id: "mock-arch2", ok: true, latency_ms: 5, bytes_read: 0, detail: "", checked_at: 0 } } } });
    await page.goto("/");
    await page.locator(".nav-item", { hasText: "Parcourir" }).click();
    await page.locator(".content .grid .card", { hasText: "archive.org" }).click();
    await page.locator(".content .grid .card", { hasText: "KindOfBlue" }).click();
  });

  test("les chips filtrent la liste via ?format=… sur l'URI de parcours", async ({ page }) => {
    const chips = page.locator(".content .chips .chip-btn");
    const rows = page.locator(".content .grid .card");
    // 4 fichiers, 4 chips (Tous formats/FLAC/MP3/DSF/DFF)
    await expect(chips).toHaveCount(4);
    await expect(rows).toHaveCount(4);

    let lastBrowse = "";
    page.on("request", (r) => { if (r.url().includes("/api/browse?uri=")) lastBrowse = r.url(); });

    await test.step("When je clique sur FLAC", async () => {
      await chips.filter({ hasText: "FLAC" }).click();
    });

    await test.step("Then seules les lignes .flac restent et la requête porte ?format=flac", async () => {
      await expect(rows).toHaveCount(2);
      await expect(rows.filter({ hasText: ".mp3" })).toHaveCount(0);
      await expect(rows.filter({ hasText: ".dsf" })).toHaveCount(0);
      await expect(chips.filter({ hasText: "FLAC" })).toHaveClass(/active/);
      expect(decodeURIComponent(lastBrowse)).toContain("src://mock-arch2/item/KindOfBlue?format=flac");
    });

    await test.step("When je clique sur DSF/DFF puis Tous formats", async () => {
      await chips.filter({ hasText: "DSF/DFF" }).click();
      await expect(rows).toHaveCount(1);
      await expect(rows.filter({ hasText: ".dsf" })).toHaveCount(1);
      expect(decodeURIComponent(lastBrowse)).toContain("format=dsf-dff");
      await chips.filter({ hasText: "Tous formats" }).click();
      await expect(rows).toHaveCount(4); // already seen: from memory (#1058)
      await expect(chips.filter({ hasText: "Tous formats" })).toHaveClass(/active/);
    });
  });
});
