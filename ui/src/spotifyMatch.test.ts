// #832 : menu « Choisir une autre vidéo » — logique pure d'affichage des
// copies candidates d'un titre Spotify.

import { describe, expect, it } from "vitest";

import type { MatchCandidate } from "./api";
import { formatDurationGap, hasChosenCopy } from "./spotifyMatch";

function cand(chosen: boolean): MatchCandidate {
  return {
    source_id: "yt",
    source_name: "YouTube",
    uri: "src://yt/video/x",
    title: "Titre",
    duration_secs: 213,
    duration_gap_secs: 0,
    accepted: true,
    chosen,
  };
}

describe("formatDurationGap (#832)", () => {
  it("affiche l'écart arrondi avec son signe", () => {
    expect(formatDurationGap(17)).toBe("+17 s");
    expect(formatDurationGap(16.6)).toBe("+17 s");
    expect(formatDurationGap(-3)).toBe("-3 s");
    expect(formatDurationGap(0)).toBe("±0 s");
    expect(formatDurationGap(-0.4)).toBe("±0 s");
  });
  it("renvoie une chaîne vide quand l'écart est inconnu", () => {
    expect(formatDurationGap(null)).toBe("");
    expect(formatDurationGap(undefined)).toBe("");
    expect(formatDurationGap(NaN)).toBe("");
  });
});

describe("hasChosenCopy (#832)", () => {
  it("détecte la copie choisie (affiche « Oublier ce choix »)", () => {
    expect(hasChosenCopy([])).toBe(false);
    expect(hasChosenCopy([cand(false), cand(false)])).toBe(false);
    expect(hasChosenCopy([cand(false), cand(true)])).toBe(true);
  });
});
