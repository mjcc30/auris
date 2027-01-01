// The playing row in each family of track list (#903).
import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { type BrowseEntry, type PlayerState, type SearchResults, type Source, type Track } from "../api";
import { nowPlaying, type NowPlaying } from "../nowPlaying";
import { resumeSearch, saveSearch } from "../searchResume";
import { Queue } from "../views/Queue";
import { SearchView } from "../views/Search";
import { BrowseCard, BrowseRow } from "./BrowseItems";
import { TrackTable } from "./TrackTable";

const track = (id: string): Track => ({
  id, title: `Title ${id}`, artist: "Artist", album: "Album", album_artist: "Artist", duration_secs: 60,
  track_number: 1, disc_number: 1, year: null, genre: null, uri: `src://s/${id}.flac`, source_id: "s",
  format: null, size_bytes: null, has_cover: false,
});
const [a, b, c] = ["a", "b", "c"].map(track);
const playing = (queue: Track[], index: number, status: PlayerState["status"] = "playing") =>
  nowPlaying({ status, current: queue[index], queue, queue_index: index } as PlayerState);

/** The text of every element marked as playing, one entry per element. */
function marked(html: string): string[] {
  const found = [...html.matchAll(/<(tr|div)\b[^>]*aria-current="true"[^>]*>/g)];
  for (const [tag] of found) expect(tag).toMatch(/class="[^"]*\bplaying\b/);
  expect((html.match(/\bplaying\b/g) || []).length).toBe(found.length);
  return found.map((m) => {
    const rest = html.slice(m.index);
    return (m[1] === "tr" ? rest.slice(0, rest.indexOf("</tr>")) : rest.slice(0, 600)).replace(/<[^>]*>/g, " ");
  });
}

const table = (tracks: Track[], current: NowPlaying | null) =>
  renderToStaticMarkup(<TrackTable tracks={tracks} current={current} playAll={() => {}} />);

describe("TrackTable (library, album, artist, playlist, favorites, search)", () => {
  it("marks one row, the playing one, also while paused", () => {
    for (const status of ["playing", "paused"] as const) {
      const rows = marked(table([a, b, c], playing([a, b, c], 1, status)));
      expect(rows).toHaveLength(1);
      expect(rows[0]).toContain("Title b");
    }
  });

  it("marks nothing while stopped", () => {
    expect(marked(table([a, b], playing([a, b], 0, "stopped")))).toHaveLength(0);
  });

  it("same track twice: marks only the occurrence that plays", () => {
    const html = table([a, b, a], playing([a, b, a], 2));
    expect(marked(html)).toHaveLength(1);
    const rows = html.split("<tbody>")[1].split("<tr").slice(1);
    expect(rows.map((r) => r.includes("playing"))).toEqual([false, false, true]);
  });
});

describe("Browse rows and cards", () => {
  const entry: BrowseEntry = { name: "Song.flac", uri: a.uri, is_dir: false, size: 1, format: null, is_audio: true };
  const props = { entry, allRoot: false, remoteCovers: false, icon: "server", dot: "", label: "", handlers: { current: { open: () => {}, menu: () => {} } }, locale: {}, folderCovers: true, tracks: { manyArtists: false, album: null } };

  it("marks the row and the card", () => {
    expect(marked(renderToStaticMarkup(<BrowseRow {...props} playing />))).toHaveLength(1);
    expect(marked(renderToStaticMarkup(<BrowseCard {...props} playing />))).toHaveLength(1);
    expect(marked(renderToStaticMarkup(<BrowseRow {...props} playing={false} />))).toHaveLength(0);
    expect(marked(renderToStaticMarkup(<BrowseCard {...props} playing={false} />))).toHaveLength(0);
  });
});

describe("Search result rows", () => {
  const group = <T,>(items: T[]) => ({ total: items.length, items });
  const results: SearchResults = {
    tracks: group([a, b]), albums: group([]), artists: group([]), playlists: group([]),
    radios: group([{ id: "r1", name: "Radio one", url: "http://radio.test/one", origin: "favorite" }]),
    sources: group([{ name: "Outside.flac", uri: "src://s/outside.flac", is_dir: false, size: 1, format: null, is_audio: true }]),
  };
  const search = (current: NowPlaying | null) => {
    saveSearch({ q: "x", src: "", cat: "all", sort: "pertinence", fmt: "all", ia: {} as never, results, expanded: {}, scrollTop: 0 });
    resumeSearch(); // the view mounts with these results
    return renderToStaticMarkup(
      <SearchView sources={[] as Source[]} q0="x" nonce={0} current={current} playAll={() => {}} playUri={() => {}} act={async () => {}} say={() => {}}
        openAlbum={() => {}} openArtist={() => {}} openSource={() => {}} favs={{ tracks: [], albums: [], artists: [] }} onToggleFav={() => {}} />,
    );
  };

  it("marks the track, the external source entry or the radio that plays", () => {
    const uris = { "Title b": b.uri, "Outside.flac": "src://s/outside.flac", "Radio one": "http://radio.test/one" };
    for (const [name, uri] of Object.entries(uris)) {
      const rows = marked(search({ uri, queue: [], index: null }));
      expect(rows, name).toHaveLength(1);
      expect(rows[0]).toContain(name);
    }
  });
});

describe("Queue", () => {
  const queue = (status: PlayerState["status"]) => renderToStaticMarkup(
    <Queue state={{ status, current: b, queue: [a, b], queue_index: 1 } as PlayerState} act={async () => {}} say={() => {}}
      playAll={() => {}} autoMix={false} onToggleAutoMix={() => {}} onStopFlow={() => {}} />,
  );

  it("marks the row at the queue index, none while stopped", () => {
    expect(marked(queue("paused"))[0]).toContain("Title b");
    expect(marked(queue("stopped"))).toHaveLength(0);
  });
});
