// What Browse shows of a track, and how it names a folder that was opened (#1135).

import { fmtTime, type BrowseEntry } from "./api";
import type { CrumbSeg } from "./breadcrumb";

/** What the tracks of a page have in common. */
export type PageTracks = { manyArtists: boolean; album: string | null };

export function pageTracks(entries: BrowseEntry[]): PageTracks {
  const tags = entries.flatMap((e) => (e.meta?.title ? [e.meta] : []));
  const albums = new Set(tags.map((m) => m.album));
  return {
    manyArtists: new Set(tags.map((m) => m.artist)).size > 1,
    album: (albums.size === 1 && tags[0].album) || null,
  };
}

/** Number and title, the artist when the page has several; `null`: the name as it is. */
export function trackLabel(e: BrowseEntry, page: PageTracks): { title: string; artist: string | null; duration: string | null } | null {
  const m = e.meta;
  // a file stays under its whole name
  if (!m?.title || e.uri.endsWith(`/${e.name}`)) return null;
  // the number the list gives (the place in a playlist), else the one in the album
  const listed = /^(\d+)\. /.exec(e.name);
  const n = listed ? Number(listed[1]) : page.album ? m.track_number : null;
  return {
    title: n ? `${n}. ${m.title}` : m.title,
    artist: (page.manyArtists && m.artist) || null,
    duration: m.duration_secs ? fmtTime(m.duration_secs) : null,
  };
}

// Names of the folders opened from outside Browse, whose address only has an id.
const opened = new Map<string, string>();
const bare = (uri: string) => uri.replace(/\/$/, "");

export function rememberName(uri: string, name: string): void {
  opened.set(bare(uri), name);
}

export function nameOf(uri: string): string | undefined {
  return opened.get(bare(uri));
}

/** An album page known by its id only takes the name its tracks give. */
export function albumName(seg: CrumbSeg, album: string | null): string {
  return (bare(seg.uri).endsWith(`/album/${seg.name}`) && album) || seg.name;
}

const ONLINE_KINDS = new Set(["qobuz", "tidal", "deezer", "jamendo", "spotifyprobe", "youtube"]);

/** The folders down to `target`, a `src://` address (#186). */
export function targetPath(target: string, kind: string | undefined): CrumbSeg[] {
  const [source, ...names] = target.slice("src://".length).split("/").filter(Boolean);
  let cur = `src://${source}`;
  const path = names.map((n, i) => {
    cur += `/${n}`;
    let name = n;
    try { name = decodeURIComponent(n); } catch { /* kept as it is */ }
    const uri = i === names.length - 1 ? target : `${cur}/`;
    return { name: nameOf(uri) ?? name, uri };
  });
  // an online service has no "album" or "playlist" folder to go back to
  const item = !!kind && ONLINE_KINDS.has(kind) && names.length === 2 && (names[0] === "album" || names[0] === "playlist");
  return item ? path.slice(1) : path;
}
