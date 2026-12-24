// #1058: after a change made by the user, the next page must not show the old data as if it were right.

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { api, type Settings, type Source, type WebdavTarget } from "./api";
import { clearCache, peek, remember } from "./pageCache";

let reply: (path: string, method: string) => { status?: number; body: unknown };
const asked = vi.fn();

beforeEach(() => {
  clearCache();
  asked.mockClear();
  reply = () => ({ body: {} });
  vi.stubGlobal("window", { dispatchEvent: vi.fn() });
  vi.stubGlobal("fetch", async (path: string, init?: RequestInit) => {
    const { status = 200, body } = reply(path, init?.method ?? "GET");
    asked(path);
    return new Response(JSON.stringify(body), { status });
  });
});
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

/** Every page kept in memory, by the name of its request. */
const pages = {
  tracks: api.tracks.key(), tracksPage: api.tracksPage.key({}), titles: api.titles.key(), facets: api.facets.key(),
  stats: api.libraryStats.key(), history: api.history.key(12), listens: api.listenStats.key("7d", 10),
  albums: api.albums.key(), album: api.album.key("al"), artists: api.artists.key(), artist: api.artist.key("ar"), artistInfo: api.artistInfo.key("ar"),
  playlists: api.playlists.key(), playlist: api.playlist.key("pl"), otherPlaylist: api.playlist.key("other"),
  favorites: api.favorites.key(), favoritesResolved: api.favoritesResolved.key(),
  pins: api.pins.key(), pinsResolved: api.pinsResolved.key(),
  sources: api.sources.key(), health: api.sourcesHealth.key(), radios: api.radios.key(),
  folder: api.browse.key("src://s/folder/"), otherFolder: api.browse.key("src://other/"),
  subscriptions: api.podcastSubscriptions.key(), podcasts: api.podcasts.key("jazz"), feed: api.podcastFeed.key("http://feed"),
};
type Page = keyof typeof pages;
const all = Object.keys(pages) as Page[];
const library: Page[] = ["tracks", "tracksPage", "titles", "facets", "stats", "history", "listens", "albums", "album", "artists", "artist", "artistInfo", "playlists", "playlist", "otherPlaylist", "favoritesResolved", "pinsResolved"];
const source: Page[] = ["sources", "health", "radios", "folder"];
const folders: Page[] = ["folder", "otherFolder"];

const visitAll = () => { for (const p of all) remember(pages[p], p); };
const forgotten = () => all.filter((p) => peek(pages[p]) === null);

const s = { id: "s" } as Source;
const cases: [string, () => Promise<unknown>, Page[]][] = [
  ["togglePin", () => api.togglePin("album", "al"), ["pins", "pinsResolved"]],
  ["toggleFavorite", () => api.toggleFavorite("album", "al"), ["favorites", "favoritesResolved"]],
  ["scan", () => api.scan("s"), [...library, "folder"]],
  ["addSource", () => api.addSource(s), source],
  ["deleteSource", () => api.deleteSource("s"), source],
  ["toggleSource", () => api.toggleSource("s", false), source],
  ["updateSource", () => api.updateSource("s", s), source],
  ["moveSourceTo", () => api.moveSourceTo("s", 0), ["sources", "health", "radios"]],
  ["oauthLogout", () => api.oauthLogout("s"), source],
  ["oauthToken", () => api.oauthToken("s", {}), source],
  ["extractSource", () => api.extractSource("s", "src://s/a.zip"), folders],
  ["recordStop", () => api.recordStop(), folders],
  ["deleteRecording", () => api.deleteRecording("src://s/a"), folders],
  ["deleteFile", () => api.deleteFile("src://s/a"), folders],
  ["copy", () => api.copy("src://s/a", "src://other/"), folders],
  ["addRadio", () => api.addRadio("FIP", "http://fip"), ["radios"]],
  ["deleteRadio", () => api.deleteRadio("r"), ["radios"]],
  ["podcastSubscribe", () => api.podcastSubscribe({ feed_url: "u", title: "", artwork: "", author: "" }), ["subscriptions"]],
  ["podcastUnsubscribe", () => api.podcastUnsubscribe("p"), ["subscriptions"]],
  ["addPlaylist", () => api.addPlaylist("new"), ["playlists"]],
  ["updatePlaylist", () => api.updatePlaylist("pl", { name: "new" }), ["playlists", "playlist", "pinsResolved"]],
  ["playlistAdd", () => api.playlistAdd("pl", "src://s/a"), ["playlists", "playlist", "pinsResolved"]],
  ["deletePlaylist", () => api.deletePlaylist("pl"), ["playlists", "playlist", "pins", "pinsResolved"]],
  ["authLogout", () => api.authLogout(), all],
  ["restore", () => api.restore(new File([], "backup")), all],
  ["restoreWebdav", () => api.restoreWebdav({} as WebdavTarget), all],
  ["systemReset", () => api.systemReset(), all],
];

describe("a change made by the user", () => {
  it.each(cases)("%s forgets the pages it changes, and only them", async (_name, change, changed) => {
    visitAll();
    await change();
    expect(forgotten().sort()).toEqual([...changed].sort());
    reply = () => ({ body: { running: false } });
    await api.scanStatus(); // ends the scan the next test must not follow
  });

  it("the result of a probe replaces the one of the list", async () => {
    const health = (source_id: string, ok: boolean) => ({ source_id, ok });
    reply = (path) => ({ body: path.endsWith("/probe") ? health("s", true) : [health("s", false), health("other", true)] });
    await api.probeSource("s");
    expect(peek(pages.health)).toEqual([health("other", true), health("s", true)]);
  });

  it("the end of a scan forgets the library, even when its page was left", async () => {
    vi.useFakeTimers();
    await api.scan("s");
    let running = true;
    reply = () => ({ body: { running } });
    visitAll(); // read while the scan goes on
    await vi.advanceTimersByTimeAsync(3000);
    expect(forgotten()).toEqual([]);
    running = false;
    await vi.advanceTimersByTimeAsync(3000);
    expect(forgotten().sort()).toEqual([...library].sort());
    asked.mockClear();
    await vi.advanceTimersByTimeAsync(60_000);
    expect(asked).not.toHaveBeenCalled();
  });

  it("a recording that ends starts a scan: its end forgets the library", async () => {
    vi.useFakeTimers();
    await api.recordStop();
    visitAll(); // read while the scan goes on
    reply = () => ({ body: { running: false } });
    await vi.advanceTimersByTimeAsync(3000);
    expect(forgotten().sort()).toEqual([...library].sort());
  });

  it("a scan is followed through an error, not once the access is refused", async () => {
    vi.useFakeTimers();
    await api.scan("s");
    asked.mockClear();
    reply = () => ({ status: 500, body: {} });
    await vi.advanceTimersByTimeAsync(9000);
    expect(asked).toHaveBeenCalledTimes(3);
    reply = () => ({ status: 401, body: {} });
    await vi.advanceTimersByTimeAsync(60_000);
    expect(asked).toHaveBeenCalledTimes(4);
  });

  it("an account connected in another tab forgets its source", async () => {
    visitAll();
    await api.oauthStart("s");
    reply = () => ({ body: { connected: false } });
    await api.oauthStatus("s");
    expect(forgotten()).toEqual([]);
    reply = () => ({ body: { connected: true } });
    await api.oauthStatus("s");
    expect(forgotten().sort()).toEqual([...source].sort());
  });
});

describe("a change made on another device", () => {
  /** Reads `ask` twice, `then` being the second answer; gives the pages forgotten. */
  async function readAgain(ask: () => Promise<unknown>, first: unknown, then: unknown) {
    vi.useFakeTimers();
    reply = () => ({ body: first });
    await ask();
    for (const p of all) if (peek(pages[p]) === null) remember(pages[p], p);
    vi.advanceTimersByTime(20_000);
    reply = () => ({ body: then });
    await ask();
    return forgotten();
  }
  const favs = (...tracks: string[]) => ({ tracks, albums: [], artists: [] });

  it("other favourites forget what was resolved from the old ones", async () => {
    expect(await readAgain(() => api.favorites(), favs("a"), favs("a", "b"))).toEqual(["favoritesResolved"]);
  });

  it("the same favourites forget nothing", async () => {
    expect(await readAgain(() => api.favorites(), favs("a"), favs("a"))).toEqual([]);
  });

  it.each([
    ["changed", [{ id: "s", path: "/new" }, { id: "other" }]],
    ["removed", [{ id: "other" }]],
  ])("a source %s forgets its folders, not those of the others", async (_what, then) => {
    expect(await readAgain(() => api.sources(), [{ id: "s", path: "/old" }, { id: "other" }], then)).toEqual(["folder"]);
  });

  it("favourites read after a heart put here do not forget twice", async () => {
    reply = () => ({ body: favs("a") });
    await api.favorites();
    await api.toggleFavorite("track", "b");
    remember(pages.favoritesResolved, "new");
    reply = () => ({ body: favs("a", "b") });
    await api.favorites();
    expect(peek(pages.favoritesResolved)).toBe("new");
  });
});

describe("another user or language", () => {
  it("an answer 401 empties the memory", async () => {
    visitAll();
    reply = () => ({ status: 401, body: { error: "unauthorized" } });
    await expect(api.queueAppend(["u"])).rejects.toThrow();
    expect(forgotten()).toEqual(all);
  });

  it("another language empties the memory, the same one keeps it", async () => {
    const settings = (language: string) => ({ appearance: { language } }) as Settings;
    reply = () => ({ body: settings("fr") });
    await api.settings();
    visitAll();
    await api.settings();
    expect(forgotten()).toEqual([]);
    reply = () => ({ body: settings("en") });
    await api.updateSettings(settings("en"));
    expect(forgotten()).toEqual(all);
  });
});

describe("titles of the library", () => {
  const total = 2500;
  beforeEach(() => {
    reply = (path) => {
      const p = new URL(path, "http://x").searchParams;
      const offset = Number(p.get("offset"));
      const n = Math.min(Number(p.get("limit")), 1000, total - offset); // the server gives 1,000 at most
      return { body: { total, items: Array.from({ length: n }, (_, i) => ({ id: `t${offset + i}` })) } };
    };
  });

  it("are read again up to the last one shown", async () => {
    vi.useFakeTimers();
    await api.titles();
    for (let i = 0; i < 6; i++) await api.moreTitles();
    vi.advanceTimersByTime(20_000);
    asked.mockClear();
    const { items } = await api.titles();
    expect(items).toHaveLength(1400);
    expect(new Set(items.map((x) => x.id)).size).toBe(1400);
    expect(asked).toHaveBeenCalledTimes(2);
  });

  it("two presses at once add the following titles once", async () => {
    await api.titles();
    await Promise.all([api.moreTitles(), api.moreTitles()]);
    expect((await api.titles()).items).toHaveLength(400);
  });
});
