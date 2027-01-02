// Panneau « Lecture en cours » (#833) : le bloc « Source » doit rendre la copie
// résolue d'un titre Spotify même quand les infos n'ont pas répondu, et ne plus
// afficher l'erreur des paroles dans l'onglet Infos.
// Rendu via react-dom/server (markup statique) : les effets ne tournent pas,
// infos/lyrics restent null — c'est précisément le cas « sans infos ».

import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import type { ResolvedSource, Source, StreamTrack, Track } from "../api";
import { setLocale } from "../i18n";

import { LyricsTail, NowPlayingPanel } from "./NowPlayingPanel";

const spotifyTrack: Track = {
  id: "sp1", title: "Never Gonna Give You Up", artist: "Rick Astley", album: "",
  album_artist: "Rick Astley", duration_secs: 213, track_number: null, disc_number: null,
  year: 1987, genre: null, uri: "spotify:track:4cOdK2wGLETKBW3PvgPWqT", source_id: "spotify",
  format: null, size_bytes: null, has_cover: false,
  external_url: "https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT",
};

const resolvedSearch: ResolvedSource = {
  uri: "src://mock-archive/file/KindOfBlue/01 - So What.mp3",
  source_id: "mock-archive",
  source_name: "Internet Archive",
  origin: "search",
};

function renderPanel(track: Track, resolved: ResolvedSource | null, tab: "cover" | "infos" | "lyrics" = "infos"): string {
  return renderToStaticMarkup(
    <NowPlayingPanel
      track={track}
      pos={12}
      tab={tab}
      setTab={() => {}}
      onClose={() => {}}
      resolved={resolved}
    />
  );
}

describe("NowPlayingPanel — bloc Source (#833)", () => {
  it("affiche la copie résolue même sans infos (recherche automatique)", () => {
    const html = renderPanel(spotifyTrack, resolvedSearch);
    expect(html).toContain("Spotify → Internet Archive (copie trouvée)");
    expect(html).toContain("Ouvrir sur le site de la source");
  });

  it("distingue une copie choisie par l'utilisateur", () => {
    const html = renderPanel(spotifyTrack, { ...resolvedSearch, origin: "chosen" });
    expect(html).toContain("Spotify → Internet Archive (copie choisie)");
  });

  it("sans copie résolue, garde le lien externe seul (comportement existant)", () => {
    const html = renderPanel(spotifyTrack, null);
    expect(html).toContain("Ouvrir sur le site de la source");
    expect(html).not.toContain("copie trouvée");
    expect(html).not.toContain("copie choisie");
  });

  it("n'affiche pas le bloc Source pour une piste sans source ni lien", () => {
    const local: Track = { ...spotifyTrack, uri: "auris://local/t1", source_id: "local", external_url: null };
    const html = renderPanel(local, null);
    expect(html).not.toContain("Ouvrir sur le site de la source");
  });
});

// The panel reads the sources in an effect, which a static render does not run:
// `initialSources` gives them.
describe("NowPlayingPanel — Deezer title (#1217)", () => {
  const deezerTrack: Track = { ...spotifyTrack, id: "dz1", uri: "src://dz/track/1", source_id: "dz", external_url: null };
  const sources: Source[] = [{ id: "dz", name: "My Deezer", enabled: true, kind: "deezer" }];
  const panel = (resolved: ResolvedSource | null, durationSecs: number) =>
    renderToStaticMarkup(
      <NowPlayingPanel track={deezerTrack} pos={12} tab="infos" setTab={() => {}} onClose={() => {}}
        resolved={resolved} durationSecs={durationSecs} initialSources={sources} />,
    );

  it("names the copy played", () => {
    expect(panel(resolvedSearch, 213)).toContain("Deezer → Internet Archive (copie trouvée)");
  });

  it("says when only the 30 s excerpt plays", () => {
    const html = panel(null, 30);
    expect(html).toContain("Deezer, extrait de 30 s");
    expect(html).not.toContain("My Deezer");
  });

  it("names the source when the whole title plays", () => {
    const html = panel(null, 213);
    expect(html).toContain("My Deezer");
    expect(html).not.toContain("extrait de 30 s");
  });
});

describe("NowPlayingPanel — a lyrics answer without text (#847)", () => {
  const tail = (source: string, isLive = false) =>
    renderToStaticMarkup(<LyricsTail lyrics={{ track_id: "t1", source, plain: null, synced: [] }} isLive={isLive} />);

  it("says the lyrics are unavailable, without a source line", () => {
    for (const html of [tail("unavailable"), tail("unavailable", true)]) {
      expect(html).toContain("Paroles indisponibles pour le moment.");
      expect(html).not.toContain("source :");
    }
  });

  it("keeps the 'nothing found' answer and its source", () => {
    expect(tail("none")).toContain("Aucune parole trouvée pour cette piste.");
    expect(tail("none")).toContain("source : aucune");
    expect(tail("none", true)).toContain("Paroles introuvables pour ce titre.");
  });

  it("translates the 'nothing found' text", () => {
    setLocale({ "Aucune parole trouvée pour cette piste.": "No lyrics found for this track." });
    try {
      expect(tail("none")).toContain("No lyrics found for this track.");
    } finally {
      setLocale();
    }
  });
});

describe("NowPlayingPanel — ICY title of a live stream (#672)", () => {
  const radio: Track = { ...spotifyTrack, id: "radio-live", title: "Radio Test", artist: "", uri: "http://stream.radio.test/live", source_id: "radio" };
  const live = (streamTitle: string | null, streamTrack: StreamTrack | null = null) =>
    renderToStaticMarkup(
      <NowPlayingPanel track={radio} pos={0} tab="cover" setTab={() => {}} onClose={() => {}}
        isLive streamTitle={streamTitle} streamTrack={streamTrack} onSearch={() => {}} />,
    );

  it("shows artist, title, the search action and the lyrics tab", () => {
    const html = live("Daft Punk - One More Time", { artist: "Daft Punk", title: "One More Time" });
    expect(html).toContain("One More Time");
    expect(html).toContain("Daft Punk");
    expect(html).toContain("Rechercher dans Auris");
    expect(html).toContain("Paroles");
  });

  it("keeps the badge and no lyrics tab for a title without separator", () => {
    const html = live("Radio Paradise");
    expect(html).not.toContain("np-icy");
    expect(html).not.toContain("Paroles");
    expect(html).toContain("Radio Paradise");
  });
});
