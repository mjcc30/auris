// The titles of the library, by pages (#89), and the list kept for its page (#1058).

import { req } from "./apiHttp";
import type { Track } from "./apiPlayer";
import { peek, query, remember } from "./pageCache";

interface TracksPage { total: number; items: Track[] }
interface TracksPageQuery { limit?: number; offset?: number; q?: string; genre?: string; decade?: number }

function fetchTracksPage(o: TracksPageQuery): Promise<TracksPage> {
  const p = new URLSearchParams();
  p.set("limit", String(o.limit ?? 200));
  p.set("offset", String(o.offset ?? 0));
  if (o.q) p.set("q", o.q);
  if (o.genre) p.set("genre", o.genre);
  if (o.decade != null) p.set("decade", String(o.decade));
  return req<TracksPage>(`/api/library/tracks/page?${p}`);
}

const TITLES_STEP = 200;
/** The most titles the server gives in one answer. */
const TITLES_MAX = 1000;

export const tracksPage = query((o: TracksPageQuery) => `tracksPage?${JSON.stringify(o)}`, 15000, fetchTracksPage);

/** The first titles, and those `moreTitles` added. */
export const titles = query(() => "tracksList", 15000, async () => {
  const want = Math.max(TITLES_STEP, peek<TracksPage>("tracksList")?.items.length ?? 0);
  let list = await fetchTracksPage({ limit: Math.min(want, TITLES_MAX) });
  while (list.items.length < Math.min(want, list.total)) {
    const offset = list.items.length;
    const next = await fetchTracksPage({ limit: Math.min(want - offset, TITLES_MAX), offset });
    if (!next.items.length) break;
    list = { total: next.total, items: [...list.items, ...next.items] };
  }
  return list;
});

export async function moreTitles(): Promise<void> {
  const offset = peek<TracksPage>("tracksList")?.items.length;
  if (offset === undefined) return;
  const next = await fetchTracksPage({ limit: TITLES_STEP, offset });
  const held = peek<TracksPage>("tracksList")?.items;
  // Emptied or read again meanwhile: these titles no longer follow the list.
  if (held?.length === offset) remember("tracksList", { total: next.total, items: [...held, ...next.items] });
}
