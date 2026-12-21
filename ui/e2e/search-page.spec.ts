import { expect, test } from "@playwright/test";

// #429 — page « Recherche » dédiée : champ XL + dé + chips de sources,
// résultats groupés par type avec compteurs.

const SOURCES = [
  { id: "mock-local", name: "Ma musique (PC)", enabled: true, kind: "local" },
  { id: "mock-archive", name: "archive.org", enabled: true, kind: "http" },
  { id: "mock-qobuz", name: "Qobuz", enabled: true, kind: "qobuz" },
  { id: "mock-off", name: "Éteinte", enabled: false, kind: "usb" },
];

test.describe("Page Recherche dédiée (#429)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/mock-sources", { data: { sources: SOURCES, health: {} } });
    await page.goto("/");
  });

  test("entrée dédiée dans la sidebar, champ XL + dé, résultats groupés avec compteurs", async ({ page }) => {
    await page.locator(".nav-item", { hasText: "Recherche" }).click();
    await expect(page.locator(".topbar-title")).toHaveText("Recherche");

    const hero = page.locator(".search-hero input");
    await expect(hero).toBeVisible();
    await expect(hero).toHaveAttribute("aria-label", "Rechercher");
    await expect(page.locator('.search-hero button[title="Recherche aléatoire"]')).toBeVisible();
    // #477 : plus d'icône loupe en tête de barre ; le bouton « Rechercher » est icône seule
    await expect(page.locator(".search-hero > svg")).toHaveCount(0);
    const submit = page.locator('.search-hero button[aria-label="Rechercher"]');
    await expect(submit.locator("svg")).toBeVisible();
    await expect(submit).toHaveText("");
    // #477 : pas de double bordure au focus — l'input n'a ni outline ni border
    // (le focus se lit sur le conteneur via :focus-within)
    await hero.click();
    await expect.poll(() => hero.evaluate((el) => getComputedStyle(el).outlineStyle)).toBe("none");
    await expect.poll(() => hero.evaluate((el) => getComputedStyle(el).borderWidth)).toBe("0px");

    // chips : toutes + 3 actives (la désactivée est masquée)
    const chips = page.locator(".chips .chip-btn");
    await expect(chips).toHaveCount(4);
    await expect(chips.nth(0)).toHaveText("Toutes les sources");

    await hero.fill("metallica");
    await submit.click(); // le bouton-icône lance la recherche (Entrée testée dans le test 2)
    await expect(page.locator(".content h2", { hasText: "Sources externes (2)" })).toBeVisible();
    const folderRow = page.locator("tr.link", { hasText: "Ride The Lightning (Album)" });
    await expect(folderRow).toHaveCount(1);
    // #772: folder rows omit the redundant browse hint
    await expect(folderRow.locator("td.meta")).toHaveText("");
  });

  test("un chip de source filtre la recherche sur cette source", async ({ page }) => {
    await page.locator(".nav-item", { hasText: "Recherche" }).click();
    const hero = page.locator(".search-hero input");
    await hero.fill("metallica");
    await hero.press("Enter");
    await expect(page.locator(".content h2", { hasText: "Sources externes (2)" })).toBeVisible();

    await page.locator(".chips .chip-btn", { hasText: "archive.org" }).click();
    await expect(page.locator(".content h2", { hasText: "Sources externes (1)" })).toBeVisible();
    await expect(page.locator(".chips .chip-btn.active")).toHaveText("archive.org");
  });

  test("le dé lance une recherche aléatoire (titre de piste locale)", async ({ page }) => {
    await page.locator(".nav-item", { hasText: "Recherche" }).click();
    await page.locator('.search-hero button[title="Recherche aléatoire"]').click();
    const hero = page.locator(".search-hero input");
    await expect(hero).not.toHaveValue("");
    // mock enrichi (#477) : la piste locale tirée au sort est retrouvée -> groupe Titres
    await expect(page.locator(".content h2", { hasText: "Titres (1)" })).toBeVisible();
    await expect(page.locator(".content table.tracks tbody tr")).toHaveCount(1);
  });

  test("chips de catégories avec compteurs + filtre par catégorie (#477)", async ({ page }) => {
    await page.locator(".nav-item", { hasText: "Recherche" }).click();
    const hero = page.locator(".search-hero input");
    await hero.fill("metallica");
    await hero.press("Enter");

    const cats = page.locator(".cat-chips .chip-btn");
    await expect(cats).toHaveCount(7); // Tous + 6 groupes non vides
    await expect(cats.nth(0)).toHaveText("Tous (10)");
    await expect(cats.nth(1)).toHaveText("Titres (2)");
    await expect(page.locator(".result-count")).toHaveText("10 résultats pour « metallica »");

    await cats.nth(2).click(); // Albums
    await expect(cats.nth(2)).toHaveClass(/active/);
    await expect(page.locator(".content h2", { hasText: "Albums (2)" })).toBeVisible();
    await expect(page.locator(".content h2", { hasText: "Titres" })).toHaveCount(0);
    await expect(page.locator(".result-count")).toHaveText("2 résultats pour « metallica »");
  });

  test("tri des résultats : pertinence (ordre backend), Titre A→Z, Durée (#477)", async ({ page }) => {
    await page.locator(".nav-item", { hasText: "Recherche" }).click();
    const hero = page.locator(".search-hero input");
    await hero.fill("metallica");
    await hero.press("Enter");
    await page.locator(".cat-chips .chip-btn", { hasText: "Titres (2)" }).click();

    const rows = page.locator(".content table.tracks tbody tr");
    await expect(rows).toHaveCount(2);
    const title = (i: number) => rows.nth(i).locator("td").nth(1);
    // pertinence = ordre renvoyé par le backend (mock : Nothing Else Matters d'abord)
    await expect(title(0)).toHaveText("Nothing Else Matters");

    await page.locator(".sort-select").selectOption("titre");
    await expect(title(0)).toHaveText("Enter Sandman");

    await page.locator(".sort-select").selectOption("duree");
    await expect(title(0)).toHaveText("Nothing Else Matters"); // 367s > 332s
  });

  test("filtre de format sur les titres + compteur au singulier (#477)", async ({ page }) => {
    await page.locator(".nav-item", { hasText: "Recherche" }).click();
    const hero = page.locator(".search-hero input");
    await hero.fill("metallica");
    await hero.press("Enter");
    await page.locator(".cat-chips .chip-btn", { hasText: "Titres (2)" }).click();

    const fmt = page.locator(".format-select");
    await expect(fmt).toBeVisible();
    await expect(fmt.locator("option")).toHaveCount(3); // Tous les formats + flac + mp3
    await fmt.selectOption("mp3");
    await expect(page.locator(".content table.tracks tbody tr")).toHaveCount(1);
    await expect(page.locator(".content table.tracks tbody tr td").nth(1)).toHaveText("Enter Sandman");
    await expect(page.locator(".result-count")).toHaveText("1 résultat pour « metallica »");
  });
});

// #468 — champ de la page Recherche : un seul conteneur bordé (--border), focus
// = outline 2px avec outline-offset sur le conteneur ; jamais de double cadre
// doré (bordure accent au focus + outline interne sur l'input).
test.describe("Champ Recherche — simple, conforme charte (#468)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/mock-sources", { data: { sources: SOURCES, health: {} } });
    await page.goto("/");
    await page.locator(".nav-item", { hasText: "Recherche" }).click();
    await expect(page.locator(".topbar-title")).toHaveText("Recherche");
  });

  test("un seul cadre au repos, ring focus 2px décalé sur le conteneur", async ({ page }) => {
    const hero = page.locator(".search-hero");
    const input = hero.locator("input");
    await expect(input).toBeVisible();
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
    // au repos (champ autofocus au chargement -> on blur d'abord) : conteneur
    // 1px --border, input sans bordure
    await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
    const rest = await hero.evaluate((el) => {
      const cs = getComputedStyle(el);
      const ci = getComputedStyle(el.querySelector("input") as HTMLElement);
      return { bw: cs.borderTopWidth, bc: cs.borderTopColor, ibw: ci.borderTopWidth };
    });
    expect(rest.ibw).toBe("0px");
    expect(rest.bw).toBe("1px");
    expect(rest.bc).toBe(tokens.border);
    // au focus : outline 2px solide accent, offset >= 2px, bordure qui ne passe
    // pas en accent, input sans outline
    await input.click();
    const foc = await hero.evaluate((el) => {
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
    expect(foc.bc).toBe(tokens.border);
    expect(foc.bc).not.toBe(tokens.accent);
  });
});

// Revue !500 — la loupe du hero est une icône en --accent seule (fond
// transparent), pas un bouton plein accent.
test.describe("Loupe du hero — icône accent seule (revue !500)", () => {
  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/mock-sources", { data: { sources: SOURCES, health: {} } });
    await page.goto("/");
    await page.locator(".nav-item", { hasText: "Recherche" }).click();
    await expect(page.locator(".topbar-title")).toHaveText("Recherche");
  });

  test("bouton Rechercher du hero : fond transparent, icône en --accent", async ({ page }) => {
    const btn = page.locator('.search-hero button[aria-label="Rechercher"]');
    await expect(btn).toBeVisible();
    const accent = await page.evaluate(() => {
      const probe = document.createElement("div");
      document.body.appendChild(probe);
      probe.style.color = "var(--accent)";
      const c = getComputedStyle(probe).color;
      probe.remove();
      return c;
    });
    const cs = await btn.evaluate((el) => {
      const s = getComputedStyle(el);
      return { bg: s.backgroundColor, color: s.color };
    });
    expect(cs.bg).toBe("rgba(0, 0, 0, 0)"); // pas de bouton plein
    expect(cs.color).toBe(accent); // icône colorée accent
  });
});

// #767 — multi-source search: group external results by source and display
// a distinct source icon with hover tooltip/aria-label on each result and track.
test.describe("Recherche multi-sources — regroupement et icône par source (#767)", () => {
  test.use({ serviceWorkers: "block" });
  const MULTI_SOURCES = [
    { id: "mock-local", name: "Ma musique (PC)", enabled: true, kind: "local" },
    { id: "mock-nas", name: "NAS musique", enabled: true, kind: "smb" },
    { id: "mock-archive", name: "Internet Archive", enabled: true, kind: "archive" },
    { id: "mock-deezer", name: "Deezer · extraits 30 s", enabled: true, kind: "deezer" },
  ];

  test.beforeEach(async ({ page }) => {
    await page.request.post("/api/__test/reset");
    await page.request.post("/api/__test/mock-sources", { data: { sources: MULTI_SOURCES, health: {} } });
    await page.route("**/api/library/search*", (route) => {
      const url = new URL(route.request().url());
      const src = url.searchParams.get("source") ?? "";
      const allTracks = [
        { id: "jm1", title: "All I Want", artist: "Joni Mitchell", album: "Blue", album_artist: "Joni Mitchell", duration_secs: 214, track_number: 1, disc_number: 1, year: 1971, genre: "Folk", uri: "src://mock-local/blue/01.flac", source_id: "mock-local", format: { kind: "flac", sample_rate: 44100, bits: 16, channels: 2 }, size_bytes: null, has_cover: false },
        { id: "jm2", title: "River", artist: "Joni Mitchell", album: "Blue", album_artist: "Joni Mitchell", duration_secs: 240, track_number: 8, disc_number: 1, year: 1971, genre: "Folk", uri: "src://mock-nas/blue/08.flac", source_id: "mock-nas", format: { kind: "flac", sample_rate: 96000, bits: 24, channels: 2 }, size_bytes: null, has_cover: false },
      ];
      const allSources = [
        { name: "River — Joni Mitchell (Archive)", uri: "src://mock-archive/item/joni-river", is_dir: true, size: null, format: null, is_audio: false },
        { name: "River (30s) — Joni Mitchell", uri: "src://mock-deezer/track/202", is_dir: false, size: null, format: null, is_audio: true },
        { name: "Blue (1971) — Joni Mitchell", uri: "src://mock-archive/item/joni-blue", is_dir: true, size: null, format: null, is_audio: false },
        { name: "All I Want (30s) — Joni Mitchell", uri: "src://mock-deezer/track/201", is_dir: false, size: null, format: null, is_audio: true },
      ];
      const tracks = src ? allTracks.filter((tr) => tr.source_id === src) : allTracks;
      const items = src ? allSources.filter((e) => e.uri.startsWith(`src://${src}/`)) : allSources;
      return route.fulfill({
        json: {
          tracks: { total: tracks.length, items: tracks },
          albums: { total: 0, items: [] },
          artists: { total: 0, items: [] },
          playlists: { total: 0, items: [] },
          radios: { total: 0, items: [] },
          sources: { total: items.length, items },
        },
      });
    });
    await page.goto("/");
    await page.locator(".nav-item", { hasText: "Recherche" }).click();
  });

  test("regroupe les sources externes par source avec sous-en-têtes, icônes distinctes et badges sur les titres", async ({ page }) => {
    const hero = page.locator(".search-hero input");
    await hero.fill("joni mitchell blue");
    await hero.press("Enter");

    await expect(page.locator(".content h2", { hasText: "Sources externes (4)" })).toBeVisible();
    const heads = page.locator(".source-group-head");
    await expect(heads).toHaveCount(2);
    await expect(heads.nth(0)).toContainText("Internet Archive");
    await expect(heads.nth(0)).toContainText("(2)");
    await expect(heads.nth(1)).toContainText("Deezer · extraits 30 s");
    await expect(heads.nth(1)).toContainText("(2)");

    // Each external result carries its source icon badge with hover title + aria-label
    const arcBadge = page.locator(".source-group").nth(0).locator(".src-badge").first();
    const dzBadge = page.locator(".source-group").nth(1).locator(".src-badge").first();
    await expect(arcBadge).toHaveAttribute("title", "Internet Archive");
    await expect(arcBadge).toHaveAttribute("aria-label", "Internet Archive");
    await expect(dzBadge).toHaveAttribute("title", "Deezer · extraits 30 s");
    await expect(dzBadge).toHaveAttribute("aria-label", "Deezer · extraits 30 s");
    // Archive and Deezer render visually distinct SVG icons
    const arcSvg = await arcBadge.locator("svg").innerHTML();
    const dzSvg = await dzBadge.locator("svg").innerHTML();
    expect(arcSvg).not.toBe(dzSvg);

    // TrackTable rows also display distinct source icons with title + aria-label
    await expect(page.locator(".content h2", { hasText: "Titres (2)" })).toBeVisible();
    const trackRows = page.locator(".content h2", { hasText: "Titres (2)" }).locator("+ table.tracks tbody tr");
    await expect(trackRows).toHaveCount(2);
    await expect(trackRows.nth(0).locator(".src-badge")).toHaveAttribute("title", "Ma musique (PC)");
    await expect(trackRows.nth(0).locator(".src-badge")).toHaveAttribute("aria-label", "Ma musique (PC)");
    await expect(trackRows.nth(1).locator(".src-badge")).toHaveAttribute("title", "NAS musique");
    await expect(trackRows.nth(1).locator(".src-badge")).toHaveAttribute("aria-label", "NAS musique");

    // Sorting inside groups works without breaking source grouping
    await page.locator(".sort-select").selectOption("titre");
    await expect(page.locator(".source-group").nth(0).locator("tbody tr").first()).toContainText("Blue (1971)");
    await expect(page.locator(".source-group").nth(1).locator("tbody tr").first()).toContainText("All I Want (30s)");
  });

  test("filtrer sur une seule source masque les sous-en-têtes tout en gardant l'icône par ligne", async ({ page }) => {
    const hero = page.locator(".search-hero input");
    await hero.fill("joni mitchell blue");
    await hero.press("Enter");
    await expect(page.locator(".source-group-head")).toHaveCount(2);

    await page.locator(".chips .chip-btn", { hasText: "Internet Archive" }).click();
    await expect(page.locator(".content h2", { hasText: "Sources externes (2)" })).toBeVisible();
    await expect(page.locator(".source-group-head")).toHaveCount(0);
    const badges = page.locator("tr.link .src-badge");
    await expect(badges).toHaveCount(2);
    await expect(badges.first()).toHaveAttribute("title", "Internet Archive");
  });
});

// #582 — a Spotify link typed in the search bar is resolved and played from the track table.
test("un lien Spotify est résolu : titre « Spotify · … », pistes, lecture en file", async ({ page }) => {
  await page.request.post("/api/__test/reset");
  await page.goto("/");
  await page.locator(".nav-item", { hasText: "Recherche" }).click();
  const hero = page.locator(".search-hero input");
  await hero.fill("https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M");
  await hero.press("Enter");
  await expect(page.locator(".artist-head h1", { hasText: "Playlist Test" })).toBeVisible();
  await expect(page.locator("table.tracks tbody tr")).toHaveCount(2);
  await page.locator("table.tracks tbody tr").nth(0).click();
  await expect.poll(async () => (await (await page.request.get("/api/state")).json()).queue.length).toBe(2);
});

// #852 — a Spotify album link opens the album view: cover, name, artist · year, and "Tout lire" queues every track.
test("un lien d'album Spotify affiche la vue album et « Tout lire » met tout en file (#852)", async ({ page }) => {
  await page.request.post("/api/__test/reset");
  await page.goto("/");
  await page.locator(".nav-item", { hasText: "Recherche" }).click();
  const hero = page.locator(".search-hero input");
  await hero.fill("https://open.spotify.com/album/4m2880jivSbbyEGAKfITCa");
  await hero.press("Enter");
  const head = page.locator(".artist-head");
  await expect(head.locator("h1")).toHaveText("Album Test");
  await expect(head).toContainText("Spotify · album");
  await expect(head).toContainText("Artiste Test · 1987 · 2 titres");
  await expect(head.locator(".cover img")).toBeVisible();
  await page.getByRole("button", { name: "Tout lire" }).click();
  await expect.poll(async () => (await (await page.request.get("/api/state")).json()).queue.length).toBe(2);
});
