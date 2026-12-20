// Panneau « Lecture en cours » (#833) : le bloc « Source » doit rendre la copie
// résolue d'un titre Spotify même quand les infos n'ont pas répondu, et ne plus
// afficher l'erreur des paroles dans l'onglet Infos.
// Rendu via react-dom/server (markup statique) : les effets ne tournent pas,
// infos/lyrics restent null — c'est précisément le cas « sans infos ».

import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import type { ResolvedSource, Track } from "../api";

import { NowPlayingPanel } from "./NowPlayingPanel";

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
