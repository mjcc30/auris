import { expect, test, type Locator, type Page } from "@playwright/test";

// #1133: `main.content` scrolls on its own, so the document never was too wide while pages slid
// sideways on a phone. These scenarios measure the content box, with long titles.

const LONG = "The Very Long Title Of A Symphonic Movement That Nobody Ever Shortened (Remastered Anniversary Edition)";
const ARTIST = "The Philharmonic Orchestra Of The Extraordinarily Long Names And Their Many Guests";
const WORD = "Donaudampfschifffahrtsgesellschaftskapitaensmuetzenhalterung";
const URL_ = `http://127.0.0.1:9/${"a-very-long-path-that-never-ends/".repeat(4)}stream.mp3`;

const tracks = [LONG, WORD, "Short"].map((title, i) => ({
  id: `long-${i}`, title, artist: i === 1 ? WORD : ARTIST, album: i === 1 ? WORD : LONG, album_artist: ARTIST,
  uri: `auris://local/long-${i}`, source_id: "local", duration_secs: 4000, has_cover: false,
}));
const albums = [LONG, WORD].map((title, i) => ({ id: `al-${i}`, title, artist: ARTIST, track_count: 3, duration_secs: 4000, cover_track_id: null, year: 1987 }));
const artists = [ARTIST, WORD].map((name, i) => ({ id: `ar-${i}`, name, album_count: 1, track_count: 3, cover_track_id: null }));
const playlist = { id: "pl-long", name: `${LONG} ${WORD}`, track_ids: tracks.map((t) => t.id), created_at: 1, rules: null };
const radio = { id: "r-long", name: `${LONG} radio`, url: URL_, origin: "favorite" };
const results = <T,>(items: T[]) => ({ total: items.length, items });

const ANSWERS: [RegExp, unknown][] = [
  [/\/api\/listens\/stats/, {
    period: "30d", total: 9,
    top_tracks: tracks.map((t) => ({ ...t, count: 12 })),
    top_artists: artists.map((a) => ({ name: a.name, count: 12 })),
    top_albums: albums.map((a) => ({ title: a.title, artist: a.artist, count: 12 })),
  }],
  [/\/api\/library\/tracks\/page/, results(tracks)],
  [/\/api\/library\/albums(\?|$)/, albums],
  [/\/api\/library\/albums\/al-\d$/, {
    album: albums[1], cover_url: null,
    tracks: tracks.map((t) => ({ ...t, track_number: 1, composer: WORD, producer: ARTIST, isrc: "FRZ039800212" })),
  }],
  [/\/api\/downloads$/, {
    jobs: (["active", "error", "done"] as const).map((status, i) => ({
      id: `dl${i}`, uri: URL_, source_id: "local", title: tracks[i].title, artist: ARTIST, album: LONG, file_name: `${WORD}.flac`,
      status, total_bytes: 123456789, done_bytes: 12345678, progress: status === "active" ? 42 : null,
      error: status === "error" ? `ouverture ${URL_}: erreur reseau` : null, created_at: 1,
    })),
  }],
  [/\/api\/plugins$/, [{ id: WORD, name: LONG, version: "1.2.3", category: "source", authors: [WORD], license: "AGPL-3.0-only", homepage: null, description: URL_, min_auris: null, dir: `C:/${WORD}/${WORD}`, bin: null, enabled: true, running: true, last_error: URL_ }]],
  [/\/api\/multiroom\/state/, {
    self_id: "me", self_name: WORD, groups: [{ id: "g", name: WORD, members: ["me", "a"] }],
    peers: [{ id: "a", name: WORD, base: URL_, version: "0.9.1", ts_ms: 1 }],
  }],
  [/\/api\/library\/artists(\?|$)/, artists],
  [/\/api\/playlists$/, [playlist]],
  [/\/api\/playlists\/pl-long$/, { playlist, tracks }],
  [/\/api\/favorites\/resolved/, { tracks, albums, artists }],
  [/\/api\/radios$/, { favorites: [radio], builtin: [], sources: [] }],
  [/\/api\/library\/search/, {
    tracks: results(tracks), albums: results(albums), artists: results(artists),
    playlists: results([playlist]), radios: results([radio]), sources: results([]),
  }],
];

/** What sticks out of the content box: `overflow-x: clip` would hide it from `scrollWidth` only. */
const sticksOut = (page: Page) => page.locator("main.content").evaluate((content) => {
  const left = content.getBoundingClientRect().left;
  const right = left + content.clientWidth;
  // A row of cards and a segmented control slide by themselves: that is meant.
  const slides = (el: Element) => {
    for (let p = el.parentElement; p && p !== content; p = p.parentElement) if (getComputedStyle(p).overflowX !== "visible") return true;
    return false;
  };
  const out = [...content.querySelectorAll("*")].filter((el) => {
    const r = el.getBoundingClientRect();
    return r.width > 1 && (r.right > right + 1 || r.left < left - 1) && !slides(el);
  }).map((el) => `${el.tagName}.${el.getAttribute("class") ?? ""}`);
  return { over: content.scrollWidth - content.clientWidth, out: out.slice(0, 5) };
});

const fits = async (page: Page) => expect.poll(() => sticksOut(page)).toEqual({ over: 0, out: [] });

async function open(page: Page, label: string) {
  await page.evaluate((text) => [...document.querySelectorAll<HTMLElement>(".nav-item")].find((e) => e.textContent?.trim() === text)?.click(), label);
  await expect(page.locator(".topbar-title")).toHaveText(label);
}

/** Buttons of the rows under 44 px, the small heart judged on the area that takes the tap. */
const smallTargets = (page: Page) => page.locator("main.content .tracks").evaluateAll((tables) => tables.flatMap((table) =>
  [...table.querySelectorAll<HTMLElement>("tbody button")].filter((b) => b.offsetParent).filter((b) => {
    b.scrollIntoView({ block: "center" });
    const r = b.getBoundingClientRect();
    const x = r.left + r.width / 2, y = r.top + r.height / 2;
    return ![[-21, 0], [21, 0], [0, -21], [0, 21]].every(([dx, dy]) => b.contains(document.elementFromPoint(x + dx, y + dy)));
  }).map((b) => b.getAttribute("title"))));

/** Narrowest title cell of the tables shown. */
const titleWidth = (page: Page) => page.locator("main.content .tracks .cell-title").evaluateAll((cells) => Math.min(...cells.map((c) => c.getBoundingClientRect().width)));

async function setUp(page: Page) {
  await page.request.post("/api/__test/reset");
  await page.request.post("/api/queue/clear");
  // A Spotify track has one more button in the queue.
  for (const [uri, title] of [["auris://local/q1", LONG], ["spotify:track:4uLU6hMCjMI75M1A2tKUQC", WORD], ["auris://local/q3", "Short"]]) {
    await page.request.post("/api/queue/add", { data: { uri, title } });
  }
  for (const [pattern, body] of ANSWERS) await page.route(pattern, (route) => route.fulfill({ json: body }));
  await page.goto("/");
  await expect(page.locator(".topbar-title")).toBeVisible();
}

// A service worker would answer before the mocked routes.
test.use({ serviceWorkers: "block" });

for (const width of [320, 360, 412]) {
  test.describe(`no sideways scroll at ${width} px (#1133)`, () => {
    test.use({ viewport: { width, height: 800 }, hasTouch: true });
    test.beforeEach(({ page }) => setUp(page));

    test("home, with the top tracks", async ({ page }) => {
      await expect(page.locator(".stat-row").first()).toBeVisible();
      await fits(page);
      // The title ends with an ellipsis, the badge stays whole.
      for (const row of await page.locator(".stat-row").all()) {
        expect(await row.locator(".badge").evaluate((b) => b.scrollWidth <= b.clientWidth && b.getBoundingClientRect().right <= b.parentElement!.getBoundingClientRect().right)).toBe(true);
      }
      await expect(page.locator(".stat-name").first()).toHaveCSS("text-overflow", "ellipsis");
    });

    test("queue: every action stays, 44 px at least, and the title is readable", async ({ page }) => {
      await open(page, "File d'attente");
      await expect(page.locator(".q-actions button")).toHaveCount(10); // 3 rows of 3, one video
      await fits(page);
      expect(await smallTargets(page)).toEqual([]);
      expect(await titleWidth(page)).toBeGreaterThanOrEqual(100);
    });

    test("library: tracks, an album and the search results", async ({ page }) => {
      await open(page, "Bibliothèque");
      await expect(page.locator(".row-actions").first()).toBeVisible();
      await fits(page);
      expect(await smallTargets(page)).toEqual([]);
      expect(await titleWidth(page)).toBeGreaterThanOrEqual(100);
      // No action left the row: Instant Mix, artist radio, favorite, options.
      await expect(page.locator(".row-actions").first().locator("button:visible")).toHaveCount(4);
      await page.locator(".seg-btn", { hasText: "Albums" }).click();
      await page.locator("main.content .card .t", { hasText: WORD }).click();
      // The album, and its table of credits.
      await expect(page.locator("main.content table.tracks")).toHaveCount(2);
      await fits(page);
      await page.locator(".topbar-search button").first().click();
      await page.locator(".topbar-search input").fill("o");
      await page.locator(".topbar-search input").press("Enter");
      await expect(page.locator("tr.link").first()).toBeVisible();
      await fits(page);
    });

    test("a playlist, with the buttons that move a track", async ({ page }) => {
      await open(page, "Listes de lecture");
      await page.locator("main.content .card").first().click();
      await expect(page.locator(".row-actions button[title='Monter']").first()).toBeVisible();
      await fits(page);
      expect(await smallTargets(page)).toEqual([]);
      expect(await titleWidth(page)).toBeGreaterThanOrEqual(100);
    });

    test("downloads, with long titles and errors", async ({ page }) => {
      await open(page, "Téléchargements");
      await expect(page.locator("main.content .tracks tbody tr")).toHaveCount(3);
      await fits(page);
      expect(await smallTargets(page)).toEqual([]);
      // The names of the columns leave the eye, not the screen readers.
      await expect(page.getByRole("columnheader", { name: "Progression" })).toHaveCount(1);
      expect((await page.locator("main.content thead").boundingBox())!.height).toBeLessThanOrEqual(1);
    });

    test("search, favorites, my radios and plugins", async ({ page }) => {
      await open(page, "Recherche");
      await page.locator("main.content input[type=text]").first().fill("o");
      await page.locator("main.content input[type=text]").first().press("Enter");
      await expect(page.locator("main.content .card").first()).toBeVisible();
      await fits(page);
      await open(page, "Favoris");
      await expect(page.locator("tr.link").first()).toBeVisible();
      await fits(page);
      await open(page, "Radios");
      await page.locator("main.content .card", { hasText: "Mes radios" }).click();
      await expect(page.locator(".browse-row .meta").first()).toBeVisible();
      await fits(page);
      expect((await page.locator(".browse-row .name").first().boundingBox())!.width).toBeGreaterThanOrEqual(80);
    });

    test("plugins and multiroom, with long names and paths", async ({ page }) => {
      await open(page, "Plugins");
      await expect(page.locator(".mr-peer")).toBeVisible();
      await fits(page);
      // The button sits in the closed side bar.
      await page.locator(".sys-icons button[aria-label='Multiroom']").dispatchEvent("click");
      await expect(page.locator(".mr-group")).toBeVisible();
      await fits(page);
    });
  });
}

// Ordinary names, as a real library and a real feed give them: a narrow screen neither cuts a
// word in the middle nor hides a detail.
const mozart = { ...tracks[2], title: "Symphony No. 40 in G minor", track_number: 1, composer: "Wolfgang Amadeus Mozart", producer: "Deutsche Grammophon", isrc: "DEF056730210" };
const show = { id: "s1", title: "The Daily Science Hour", author: "Public Radio International", feed_url: "http://podcast.test/feed.xml", artwork: "", description: "", subscribed: true };
const episode = (i: number, title: string) => ({ id: `e${i}`, title, url: `http://podcast.test/${i}.mp3`, pub_date: "Tue, 10 Jun 2025 04:00:00 +0000", duration_secs: 3753, description: "", image: "", length_bytes: null });
const station = { id: "st", name: "Radio Paradise Main Mix", url: "http://radio.test/stream", favicon: "", bitrate: 320, codec: "aac", votes: 1, tags: "eclectic,progressive rock,electronica", country: "The United States Of America" };
const ORDINARY: [RegExp, unknown][] = [
  [/\/api\/library\/albums\/al-\d$/, { album: albums[0], cover_url: null, tracks: [mozart, { ...mozart, id: "long-3", track_number: 2, producer: null }] }],
  [/\/api\/podcasts\/subscriptions$/, [show]],
  [/\/api\/podcasts\/feed/, { ...show, episodes: [episode(1, "How the oceans keep their memory of the last ice age"), episode(2, "Questions from listeners")] }],
  [/\/api\/radios\/dir\/stations/, [station]],
];

/** Words that stand on two lines. */
const brokenWords = (box: Locator) => box.evaluateAll((els) => els.flatMap((el) => {
  const broken: string[] = [];
  const walker = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    for (const word of node.textContent!.matchAll(/\S+/g)) {
      const range = document.createRange();
      range.setStart(node, word.index);
      range.setEnd(node, word.index + word[0].length);
      if (new Set([...range.getClientRects()].map((r) => Math.round(r.top))).size > 1) broken.push(word[0]);
    }
  }
  return broken;
}));

/** Texts larger than their box. */
const cutTexts = (texts: Locator) => texts.evaluateAll((els) =>
  els.filter((el) => el.scrollWidth > el.clientWidth || el.scrollHeight > el.clientHeight + 1).map((el) => el.textContent));

for (const width of [320, 360, 412]) {
  test.describe(`ordinary names stay readable at ${width} px (#1133)`, () => {
    test.use({ viewport: { width, height: 800 }, hasTouch: true });
    test.beforeEach(async ({ page }) => {
      await setUp(page);
      for (const [pattern, body] of ORDINARY) await page.route(pattern, (route) => route.fulfill({ json: body }));
    });

    const openRadios = async (page: Page, tile: string) => {
      await open(page, "Radios");
      await page.locator("main.content .card", { hasText: tile }).click();
    };
    const rowsReadable = async (page: Page) => {
      await fits(page);
      expect(await cutTexts(page.locator(".browse-row .name, .browse-row .meta"))).toEqual([]);
      expect(await brokenWords(page.locator(".browse-row"))).toEqual([]);
      // The details stand right under the name.
      const name = (await page.locator(".browse-row .name").first().boundingBox())!;
      const meta = (await page.locator(".browse-row .meta").first().boundingBox())!;
      expect(meta.x).toBe(name.x);
      expect(meta.y - name.y - name.height).toBeLessThan(12);
    };

    test("the credits of an album: whole words, each with its label", async ({ page }) => {
      await open(page, "Bibliothèque");
      await page.locator(".seg-btn", { hasText: "Albums" }).click();
      await page.locator("main.content .card .t").first().click();
      const credits = page.locator("main.content table.tracks").nth(1);
      await expect(credits).toContainText("Wolfgang Amadeus Mozart");
      await fits(page);
      expect(await brokenWords(credits)).toEqual([]);
      const labels = await credits.locator("tbody tr").first().locator("td").evaluateAll((cells) => cells.map((c) => getComputedStyle(c, "::before").content));
      expect(labels.slice(2)).toEqual(['"Compositeur"', '"Producteur"', '"ISRC"']);
      // No label without its value.
      await expect(credits.locator("tbody tr").nth(1).locator("td").nth(3)).toBeHidden();
      await expect(credits.getByRole("columnheader")).toHaveCount(5);
    });

    test("an episode: its title, its date and its duration", async ({ page }) => {
      await openRadios(page, "Podcasts");
      await page.locator(".browse-row", { hasText: show.title }).click();
      await expect(page.locator(".browse-row .meta").first()).toHaveText("Tue, 10 Jun 2025 04:00:00 +0000 · 62:33");
      await rowsReadable(page);
    });

    test("a radio station: its codec, country and tags", async ({ page }) => {
      await openRadios(page, "Top radios");
      await expect(page.locator(".browse-row .meta").first()).toContainText("electronica");
      await rowsReadable(page);
    });
  });
}

test.describe("downloads on a tablet (#1133)", () => {
  test.use({ viewport: { width: 700, height: 800 } });

  test("a narrow table stacks its rows, so words are not cut", async ({ page }) => {
    await setUp(page);
    await open(page, "Téléchargements");
    await expect(page.locator("main.content .tracks tbody tr")).toHaveCount(3);
    await fits(page);
    const title = await page.locator("main.content .tracks tbody td").first().boundingBox();
    expect(title!.width).toBeGreaterThan(500);
  });
});

test.describe("top tracks in three columns (#1133)", () => {
  test.use({ viewport: { width: 1280, height: 800 } });

  test("a download with a long address does not widen a wide screen either", async ({ page }) => {
    await setUp(page);
    await open(page, "Téléchargements");
    await expect(page.locator("main.content .tracks tbody tr")).toHaveCount(3);
    await fits(page);
  });

  test("long titles leave the columns equal and the badges whole", async ({ page }) => {
    await setUp(page);
    await expect(page.locator(".stat-row").first()).toBeVisible();
    await fits(page);
    const widths = await page.locator(".stats-cols > div").evaluateAll((cols) => cols.map((c) => Math.round(c.getBoundingClientRect().width)));
    expect(new Set(widths).size).toBe(1);
  });
});

test.describe("the header band reaches both edges (#1133)", () => {
  for (const width of [360, 412, 700, 1280]) {
    test(`at ${width} px, aligned with the content and still sticky`, async ({ page }) => {
      await page.setViewportSize({ width, height: 500 });
      await setUp(page);
      const band = () => page.locator("main.content").evaluate((c) => {
        const box = c.getBoundingClientRect();
        const bar = c.querySelector(".topbar")!.getBoundingClientRect();
        return { left: bar.left - box.left, right: box.left + c.clientWidth - bar.right, top: bar.top - box.top };
      });
      await expect.poll(band).toEqual({ left: 0, right: 0, top: 0 });
      // The title, or the menu button before it, starts where the content starts.
      const start = await page.locator(".topbar > :visible").first().boundingBox();
      const content = await page.locator("main.content .toolbar").first().boundingBox();
      expect(Math.round(start!.x)).toBe(Math.round(content!.x));
      await page.locator("main.content").evaluate((c) => c.scrollTo(0, 400));
      await expect.poll(band).toEqual({ left: 0, right: 0, top: 0 });
    });
  }
});

test.describe("a long message on a 360 px screen (#1133)", () => {
  test.use({ viewport: { width: 360, height: 740 }, hasTouch: true });

  test("the error and the message show whole, both sides visible", async ({ page }) => {
    let socket: import("@playwright/test").WebSocketRoute | undefined;
    await page.routeWebSocket(/\/ws\?/, (ws) => { ws.connectToServer(); socket = ws; });
    await setUp(page);
    await expect.poll(() => !!socket).toBe(true);
    socket!.send(JSON.stringify({ type: "error", payload: { message: `ouverture ${URL_}: erreur reseau` } }));
    socket!.send(JSON.stringify({ type: "info", payload: { message: `${WORD}${WORD}` } }));
    for (const toast of [page.locator(".toast.error"), page.locator(".toast-region [role='status'] .toast")]) {
      await expect(toast).toBeVisible();
      const m = await toast.evaluate((el) => {
        const r = el.getBoundingClientRect();
        return { left: r.left, right: window.innerWidth - r.right, cut: el.scrollWidth - el.clientWidth };
      });
      expect(m.left).toBeGreaterThanOrEqual(0);
      expect(m.right).toBeGreaterThanOrEqual(0);
      expect(m.cut).toBe(0);
    }
  });
});
