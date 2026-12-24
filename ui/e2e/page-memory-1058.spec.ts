import { expect, test, type Page, type Route } from "@playwright/test";

// #1058: a page already seen shows its content at once, where it was left, even
// on a slow network; what changed meanwhile appears by itself.

test.use({ serviceWorkers: "block" }); // the service worker answers before page.route

const SLOW = 1200;
const many = <T,>(n: number, make: (i: number) => T): T[] => Array.from({ length: n }, (_, i) => make(i));
const track = (i: number) => ({
  id: `t${i}`, uri: `src://s/${i}.flac`, title: `Titre ${i}`, artist: "Artiste", album: "Album", source_id: "s", duration_secs: 60, format: null, has_cover: false,
});
const playlist = (i: number) => ({ id: `p${i}`, name: `Liste ${i}`, track_ids: ["t1"], rules: null, created_at: 1 });
const albums = many(80, (i) => ({ id: `a${i}`, title: `Album ${i}`, artist: "Artiste", year: 2000, cover_track_id: null, track_count: 3, duration_secs: 60 }));
const folder = many(120, (i) => ({ name: `Dossier ${i}`, uri: `src://s/${i}/`, is_dir: true, size: null, format: null, is_audio: false }));

/** A slow server; the test can change its answers and read what was asked. */
async function slowServer(page: Page) {
  const server = {
    delay: SLOW,
    log: [] as string[],
    answers: {
      "/api/library/tracks/page": { total: 80, items: many(80, track) },
      "/api/library/albums": albums,
      "/api/library/artists": many(80, (i) => ({ id: `ar${i}`, name: `Artiste ${i}`, album_count: 1 })),
      "/api/library/facets": { genres: [], decades: [] },
      "/api/playlists": many(80, playlist),
      "/api/playlists/p1": { playlist: playlist(1), tracks: many(3, track) },
      "/api/radios": { favorites: many(80, (i) => ({ id: `r${i}`, name: `Radio ${i}`, url: `http://radio/${i}`, origin: "user" })), builtin: [], sources: [] },
      "/api/favorites/resolved": { tracks: many(80, track), albums: [], artists: [] },
      "/api/browse": folder,
    } as Record<string, unknown>,
  };
  await page.request.post("/api/__test/reset");
  await page.request.post("/api/__test/mock-sources", { data: { sources: [{ id: "s", name: "Ma source", enabled: true, kind: "local" }], health: {} } });
  await page.route("**/api/**", async (route: Route) => {
    const { pathname, search } = new URL(route.request().url());
    if (!(pathname in server.answers) || route.request().method() !== "GET") return route.fallback();
    server.log.push(`start ${pathname}${search}`);
    await new Promise((done) => setTimeout(done, server.delay));
    server.log.push(`end ${pathname}${search}`);
    await route.fulfill({ json: server.answers[pathname] }).catch(() => {}); // the page may be closed
  });
  return server;
}

const nav = (page: Page, label: string) => page.locator(".nav-item", { hasText: label });

/** Presses an item of the menu; gives what the page shows two images later, before any slow answer. */
async function pressed(page: Page, label: string) {
  return nav(page, label).evaluate(async (item) => {
    (item as HTMLElement).click();
    for (let i = 0; i < 2; i++) await new Promise(requestAnimationFrame);
    const box = document.querySelector<HTMLElement>("main.content")!;
    return { text: box.innerText, top: box.scrollTop };
  });
}

type Visit = { name: string; nav: string; open?: (page: Page) => Promise<void>; text: string };
const visits: Visit[] = [
  { name: "library titles", nav: "Bibliothèque", text: "Titre 79" },
  { name: "library albums", nav: "Bibliothèque", text: "Album 79", open: (page) => page.locator(".seg-btn", { hasText: "Albums" }).click() },
  { name: "library artists", nav: "Bibliothèque", text: "Artiste 79", open: (page) => page.locator(".seg-btn", { hasText: "Artistes" }).click() },
  { name: "playlists", nav: "Listes de lecture", text: "Liste 79" },
  { name: "favourites", nav: "Favoris", text: "Titre 79" },
  { name: "a folder", nav: "Parcourir", text: "Dossier 119", open: (page) => page.locator(".content .card", { hasText: "Ma source" }).first().click() },
  { name: "favourite radios", nav: "Radios", text: "Radio 79", open: (page) => page.locator(".content .card", { hasText: "Mes radios" }).click() },
];

for (const v of visits) {
  test(`coming back to ${v.name} shows it at once, where it was left`, async ({ page }) => {
    await page.clock.install();
    await slowServer(page);
    await page.goto("/");
    await nav(page, v.nav).click();
    await v.open?.(page);
    const content = page.locator("main.content");
    await expect(content).toContainText(v.text);
    await content.evaluate((el) => { el.scrollTop = 400; });
    await expect.poll(() => content.evaluate((el) => el.scrollTop)).toBe(400);
    await nav(page, "File d'attente").click();
    await expect(page.locator(".topbar-title")).toContainText("File d'attente");
    await page.clock.fastForward(60_000);

    const back = await pressed(page, v.nav);
    expect(back.text).toContain(v.text);
    expect(back.text).not.toContain("Chargement");
    expect(back.top).toBe(400);
  });
}

test("a folder of 4,000 files comes back on the same files, then whole", async ({ page }) => {
  test.setTimeout(60_000);
  await page.clock.install();
  const server = await slowServer(page);
  server.answers["/api/browse"] = many(4000, (i) => ({ name: `Piste ${i}.flac`, uri: `src://s/${i}.flac`, is_dir: false, size: 1000, format: null, is_audio: true }));
  await page.goto("/");
  await nav(page, "Parcourir").click();
  await page.locator(".content .card", { hasText: "Ma source" }).first().click();
  const content = page.locator("main.content");
  const whole = () => expect(content.locator(".card")).toHaveCount(4000, { timeout: 20_000 });
  await whole();
  /** The first card on the screen, and its place. */
  const seen = () => content.evaluate((box) => {
    const top = box.getBoundingClientRect().top;
    const card = [...box.querySelectorAll(".card")].find((c) => c.getBoundingClientRect().bottom > top)!;
    return { name: card.querySelector(".t")!.textContent, y: Math.round(card.getBoundingClientRect().top), cards: box.querySelectorAll(".card").length };
  });
  await content.evaluate((el) => { el.scrollTop = 30_000; });
  await page.waitForTimeout(200); // the scroll event
  const left = await seen();
  await nav(page, "File d'attente").click();
  await expect(page.locator(".topbar-title")).toContainText("File d'attente");

  await nav(page, "Parcourir").evaluate((item) => {
    // What the very first drawing shows
    const box = document.querySelector("main.content")!;
    new MutationObserver((_, me) => {
      const cards = box.querySelectorAll(".card");
      if (!cards.length) return;
      me.disconnect();
      const top = box.getBoundingClientRect().top;
      const card = [...cards].find((c) => c.getBoundingClientRect().bottom > top);
      (window as unknown as { first: unknown }).first = { name: card?.querySelector(".t")?.textContent, y: Math.round(card?.getBoundingClientRect().top ?? 0), cards: cards.length };
    }).observe(box, { childList: true, subtree: true });
    (item as HTMLElement).click();
  });
  await whole();
  expect(await page.evaluate(() => (window as unknown as { first: unknown }).first)).toEqual({ ...left, cards: 120 });
  expect(await seen()).toEqual(left);
});

test("a source opened again from the menu opens at its root", async ({ page }) => {
  await slowServer(page);
  await page.request.post("/api/__test/mock-sources", { data: { sources: ["s", "b"].map((id) => ({ id, name: `Source ${id}`, enabled: true, kind: "local" })), health: {} } });
  const asked: string[] = [];
  await page.route("**/api/browse?**", (r) => {
    const uri = new URL(r.request().url()).searchParams.get("uri")!;
    asked.push(uri);
    return r.fulfill({ json: [{ ...folder[0], name: `Dans ${uri}`, uri: `${uri}deep/` }] });
  });
  await page.goto("/");
  const content = page.locator("main.content");
  await page.locator(".src-item", { hasText: "Source s" }).click();
  await content.locator(".card", { hasText: "Dans src://s/" }).click();
  await expect(content).toContainText("Dans src://s/deep/");
  await page.locator(".src-item", { hasText: "Source b" }).click();
  await expect(content).toContainText("Dans src://b/");
  await page.locator(".src-item", { hasText: "Source s" }).click();
  await expect(content).toContainText("Dans src://s/");
  await expect(content).not.toContainText("Dans src://s/deep/");
  expect(asked).toEqual(["src://s/", "src://s/deep/", "src://b/"]); // the root of s was in memory
});

/** Scrolls the page shown to 400. */
async function scrolled(page: Page) {
  const content = page.locator("main.content");
  await content.evaluate((el) => { el.scrollTop = 400; });
  await expect.poll(() => content.evaluate((el) => el.scrollTop)).toBe(400);
  await page.waitForTimeout(100); // the scroll event
}
const top = (page: Page) => page.locator("main.content").evaluate((el) => el.scrollTop);

test("a source opened again from the menu opens at its top", async ({ page }) => {
  const server = await slowServer(page);
  server.delay = 50;
  await page.request.post("/api/__test/mock-sources", { data: { sources: ["s", "b"].map((id) => ({ id, name: `Source ${id}`, enabled: true, kind: "local" })), health: {} } });
  await page.goto("/");
  const content = page.locator("main.content");
  await page.locator(".src-item", { hasText: "Source s" }).click();
  await expect(content).toContainText("Dossier 119");
  await scrolled(page);
  await page.locator(".src-item", { hasText: "Source b" }).click();
  await expect(page.locator(".src-item.active")).toContainText("Source b");
  await expect(content).toContainText("Dossier 119");
  await page.locator(".src-item", { hasText: "Source s" }).click();
  await expect(page.locator(".src-item.active")).toContainText("Source s");
  await expect(content).toContainText("Dossier 119");
  expect(await top(page)).toBe(0);
});

test("an artist opens at its top, and is where it was left after one of its albums", async ({ page }) => {
  const server = await slowServer(page);
  server.delay = 50;
  server.answers["/api/library/artists/ar1"] = { artist: { id: "ar1", name: "Artiste 1", album_count: 1 }, tracks: many(80, track), albums: [albums[0]], genres: [], year_min: null, year_max: null };
  server.answers["/api/library/albums/a0"] = { album: albums[0], tracks: many(3, track) };
  await page.goto("/");
  const content = page.locator("main.content");
  const openArtist = async () => {
    await nav(page, "Bibliothèque").click();
    await page.locator(".seg-btn", { hasText: "Artistes" }).click();
    await content.locator(".artist-card", { hasText: "Artiste 1" }).first().click();
    await expect(content).toContainText("Titre 79");
  };
  await openArtist();
  await scrolled(page);
  await content.locator(".card", { hasText: "Album 0" }).first().evaluate((card) => (card as HTMLElement).click());
  await expect(content).not.toContainText("Titre 79");
  await content.getByRole("button", { name: "Retour" }).click();
  await expect(content).toContainText("Titre 79");
  expect(await top(page)).toBe(400);

  await nav(page, "File d'attente").click();
  await expect(content).not.toContainText("Titre 79"); // hidden, not left, until the code of the queue is there
  await openArtist();
  expect(await top(page)).toBe(0);
});

/** Opens a page 9 s after the application: App.tsx reads its answers again 11 s later, when the page is less than 15 s old. */
async function openedJustBefore(page: Page, open: () => Promise<void>) {
  await page.clock.install();
  const server = await slowServer(page);
  server.delay = 0;
  server.answers["/api/favorites"] = { tracks: ["t0"], albums: [], artists: [] };
  server.answers["/api/favorites/resolved"] = { tracks: [track(0)], albums: [], artists: [] };
  await page.goto("/");
  await expect(page.locator(".src-item")).toContainText("Ma source");
  await page.clock.runFor(9000);
  await open();
  return { server, asked: (path: string) => server.log.filter((l) => l === `start ${path}`).length };
}

test("a favourite added on another device appears on the open page", async ({ page }) => {
  const content = page.locator("main.content");
  const { server, asked } = await openedJustBefore(page, () => nav(page, "Favoris").click());
  await expect(content).toContainText("Titres (1)"); // the home page has no such heading
  expect([asked("/api/favorites"), asked("/api/favorites/resolved")]).toEqual([1, 1]);
  server.answers["/api/favorites"] = { tracks: ["t0", "t1"], albums: [], artists: [] };
  server.answers["/api/favorites/resolved"] = { tracks: [track(0), track(1)], albums: [], artists: [] };
  await page.clock.runFor(12_000);
  await expect(content).toContainText("Titres (2)");
  expect([asked("/api/favorites"), asked("/api/favorites/resolved")]).toEqual([2, 2]);
});

test("a favourite removed on this device makes one request of each", async ({ page }) => {
  const content = page.locator("main.content");
  const { server, asked } = await openedJustBefore(page, () => nav(page, "Favoris").click());
  await expect(content).toContainText("Titres (1)");
  server.answers["/api/favorites"] = { tracks: [], albums: [], artists: [] };
  server.answers["/api/favorites/resolved"] = { tracks: [], albums: [], artists: [] };
  await content.locator("tr", { hasText: "Titre 0" }).locator(".fav-heart").click();
  await expect(content).not.toContainText("Titre 0");
  await page.clock.runFor(3000);
  expect([asked("/api/favorites"), asked("/api/favorites/resolved")]).toEqual([2, 2]);
});

test("a source changed on another device refreshes its open folder", async ({ page }) => {
  const content = page.locator("main.content");
  const { server } = await openedJustBefore(page, () => page.locator(".src-item", { hasText: "Ma source" }).click());
  await expect(content).toContainText("Dossier 119");
  server.answers["/api/browse"] = [{ ...folder[0], name: "Nouveau dossier" }];
  await page.request.post("/api/__test/mock-sources", { data: { sources: [{ id: "s", name: "Ma source", enabled: true, kind: "local", path: "/elsewhere" }], health: {} } });
  await page.clock.runFor(12_000);
  await expect(content).toContainText("Nouveau dossier");
});

test("what changed on the server meanwhile appears by itself", async ({ page }) => {
  await page.clock.install();
  const server = await slowServer(page);
  await page.goto("/");
  await nav(page, "Listes de lecture").click();
  await expect(page.locator(".content .card", { hasText: "Liste 1" }).first()).toBeVisible();
  await nav(page, "Radios").click();
  server.answers["/api/playlists"] = [playlist(1), { ...playlist(2), name: "Ajoutée ailleurs" }];
  await page.clock.fastForward(60_000);

  expect((await pressed(page, "Listes de lecture")).text).toContain("Liste 79");
  await expect(page.locator(".content .card", { hasText: "Ajoutée ailleurs" })).toBeVisible();
  await expect(page.locator(".content .card", { hasText: "Liste 79" })).toHaveCount(0);
});

test("a server that no longer answers keeps the page shown", async ({ page }) => {
  await page.clock.install();
  await slowServer(page);
  await page.goto("/");
  await nav(page, "Listes de lecture").click();
  await expect(page.locator(".content")).toContainText("Liste 79");
  await nav(page, "Radios").click();
  await page.clock.fastForward(60_000);
  await page.route("**/api/playlists", (r) => r.fulfill({ status: 500, json: { error: "panne" } }));
  const failed = page.waitForResponse((r) => r.url().endsWith("/api/playlists") && r.status() === 500);
  await nav(page, "Listes de lecture").click();
  await failed;
  await expect(page.locator(".content")).toContainText("Liste 79");
});

test("the usual pages are loaded in the background, one at a time, never a source", async ({ page }) => {
  const server = await slowServer(page);
  server.delay = 100;
  await page.goto("/");
  await expect.poll(() => server.log).toContain("end /api/radios");
  const usual = ["/api/library/tracks/page?limit=200&offset=0", "/api/playlists", "/api/radios"];
  // Nothing else is asked from the start of the first one to the end of the last one.
  expect(server.log.slice(server.log.indexOf(`start ${usual[0]}`))).toEqual(usual.flatMap((p) => [`start ${p}`, `end ${p}`]));
  expect(server.log.join()).not.toContain("/api/browse");

  server.delay = 5000;
  await nav(page, "Listes de lecture").click();
  await expect(page.locator("main.content")).toContainText("Liste 79", { timeout: 1000 });
});

test("nothing is loaded in the background when the phone saves data", async ({ page }) => {
  await page.addInitScript(() => Object.defineProperty(navigator, "connection", { value: { saveData: true } }));
  const server = await slowServer(page);
  server.delay = 50;
  await page.goto("/");
  await expect(page.locator(".content")).toContainText("Album 1");
  await page.waitForTimeout(1500);
  expect(server.log.join()).not.toMatch(/limit=200|playlists|radios/);
});

test("a refused access shows nothing of what was in memory", async ({ page }) => {
  await page.clock.install();
  await slowServer(page);
  await page.goto("/");
  await nav(page, "Listes de lecture").click();
  await expect(page.locator(".content")).toContainText("Liste 79");
  await nav(page, "Radios").click();
  await page.clock.fastForward(60_000);
  await page.route("**/api/auth/status", (r) => r.fulfill({ json: { required: true, authenticated: false } }));
  await page.route("**/api/playlists", (r) => r.fulfill({ status: 401, json: { error: "unauthorized" } }));
  await nav(page, "Listes de lecture").click();
  await expect(page.locator("input[type=password]")).toBeVisible();
  await expect(page.locator("body")).not.toContainText("Liste 79");
});
