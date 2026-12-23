// TrackTable (#833) : album vide ou « Album inconnu » → « — », format absent
// → « — » au lieu d'un badge vide, variante « codec » affichée (ex. « MP3 »).
// Rendu via react-dom/server (markup statique) : pas besoin de DOM.

import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import type { Track } from "../api";

import { TrackTable } from "./TrackTable";

const base: Track = {
  id: "t1", title: "Titre", artist: "Artiste", album: "Album", album_artist: "Artiste",
  duration_secs: 200, track_number: 1, disc_number: 1, year: 2024, genre: null,
  uri: "auris://local/t1", source_id: "local",
  format: { kind: "flac", sample_rate: 44100, bits: 16, channels: 2 },
  size_bytes: null, has_cover: false,
};

function renderRows(tracks: Track[]): string {
  return renderToStaticMarkup(<TrackTable tracks={tracks} playAll={() => {}} />);
}

describe("TrackTable — album et format (#833)", () => {
  it("album vide → « — » dans la cellule album", () => {
    const html = renderRows([{ ...base, album: "" }]);
    expect(html).toContain('title="Artiste">Artiste</td><td class="hide-sm cell-text col-album">—</td>');
  });

  it("album « Album inconnu » → « — »", () => {
    const html = renderRows([{ ...base, album: "Album inconnu" }]);
    expect(html).toContain('title="Artiste">Artiste</td><td class="hide-sm cell-text col-album" title="Album inconnu">—</td>');
  });

  it("album connu inchangé", () => {
    const html = renderRows([{ ...base, album: "Blue" }]);
    expect(html).toContain('title="Artiste">Artiste</td><td class="hide-sm cell-text col-album" title="Blue">Blue</td>');
  });

  it("format absent → « — » au lieu d'un badge vide", () => {
    const html = renderRows([{ ...base, album: "Blue", format: null }]);
    expect(html).toContain('title="Blue">Blue</td><td class="hide-sm col-format">—</td>');
    expect(html).not.toContain('<span class="badge"></span>');
  });

  it("variante « codec » → badge avec le codec (ex. « MP3 »)", () => {
    const html = renderRows([{ ...base, format: { kind: "codec", codec: "mp3" } }]);
    expect(html).toContain('<span class="badge">MP3</span>');
  });
});
