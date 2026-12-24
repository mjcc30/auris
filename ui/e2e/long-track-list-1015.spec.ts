import { expect, test, type Page } from "@playwright/test";

// #1015: a long track list is drawn in parts; playing and moving keep working on
// the whole list, and "Voir plus" leaves the focus and the scroll where they were.

test.use({ serviceWorkers: "block" });

const track = (i: number) => ({
  id: `long-${i}`, uri: `src://s/long-${i}.flac`, title: `Long ${String(i + 1).padStart(3, "0")}`, artist: "Artist",
  album: "Blue", source_id: "local", duration_secs: 60, format: null,
});

/** Opens a playlist of 450 tracks that keeps the order it is given. */
async function openLongPlaylist(page: Page) {
  let tracks = Array.from({ length: 450 }, (_, i) => track(i));
  const playlist = () => ({ id: "long", name: "Long list", track_ids: tracks.map((t) => t.id), rules: null });
  await page.route("**/api/playlists", (r) => r.fulfill({ json: [playlist()] }));
  await page.route("**/api/playlists/long", (r) => {
    const ids = r.request().method() === "PATCH" ? (r.request().postDataJSON() as { track_ids: string[] }).track_ids : null;
    if (ids) tracks = ids.map((id) => tracks.find((t) => t.id === id)!);
    return r.fulfill({ json: ids ? playlist() : { playlist: playlist(), tracks } });
  });
  await page.goto("/");
  await page.locator(".nav-item", { hasText: "Listes de lecture" }).click();
  await page.locator(".content .card", { hasText: "Long list" }).click();
}

const rows = (page: Page) => page.locator(".content table.tracks tbody tr");
const more = (page: Page) => page.locator(".content button", { hasText: "Voir plus" });
const scrollTop = (page: Page) => page.locator("main.content").evaluate((el) => el.scrollTop);

test.beforeEach(async ({ page }) => {
  await page.request.post("/api/__test/reset");
  await openLongPlaylist(page);
  await expect(rows(page)).toHaveCount(200);
});

test("shows more rows without moving the focus or the scroll", async ({ page }) => {
  await expect(more(page)).toHaveText("Voir plus (250 restantes)");
  await more(page).scrollIntoViewIfNeeded();
  await more(page).focus();
  const before = await scrollTop(page);
  await page.keyboard.press("Enter");
  await expect(rows(page)).toHaveCount(400);
  await expect(more(page)).toHaveText("Voir plus (50 restantes)");
  await expect(more(page)).toBeFocused();
  expect(await scrollTop(page)).toBe(before);

  // The last press removes the button: the focus goes to the row in its place.
  await more(page).scrollIntoViewIfNeeded();
  const last = await scrollTop(page);
  await page.keyboard.press("Enter");
  await expect(rows(page)).toHaveCount(450);
  await expect(more(page)).toHaveCount(0);
  await expect(rows(page).nth(400).locator("button:not(:disabled)").first()).toBeFocused();
  expect(await scrollTop(page)).toBe(last);
});

test("a click on a row plays the rest of the whole list", async ({ page }) => {
  const sent = page.waitForRequest((r) => r.url().endsWith("/api/player/play"));
  await rows(page).nth(199).locator(".cell-title").click();
  const body = (await sent).postDataJSON() as { queue: { id: string }[]; index: number };
  expect(body.queue).toHaveLength(251);
  expect(body.queue[0].id).toBe("long-199");
  expect(body.queue[250].id).toBe("long-449");
});

test("moves a track down and up across the last drawn row", async ({ page }) => {
  await rows(page).nth(199).getByTitle("Descendre").click();
  await expect(rows(page)).toHaveCount(201);
  await expect(rows(page).nth(200)).toContainText("Long 200");
  await expect(rows(page).nth(199)).toContainText("Long 201");
  await rows(page).nth(200).getByTitle("Monter").click();
  await expect(rows(page).nth(199)).toContainText("Long 200");
  await expect(rows(page).nth(200)).toContainText("Long 201");
});
