// Tests unitaires des helpers de tri/filtrage de la page Recherche v2 (#477).

import { describe, expect, it } from "vitest";

import type { SearchResults, Track } from "./api";
import {
  catTotal,
  effectiveCat,
  extFmtOf,
  filterFormat,
  sortBy,
  toTriple,
  totalOf,
  trackFormats,
  withFormatQuery,
  type Triple,
} from "./searchSort";

function results(partial: Partial<SearchResults>): SearchResults {
  const empty = { total: 0, items: [] as never[] };
  return {
    tracks: empty,
    albums: empty,
    artists: empty,
    playlists: empty,
    ...partial,
  } as SearchResults;
}

const tracks: Track[] = [
  { id: "t1", title: "Nothing Else Matters", artist: "Metallica", duration_secs: 367 } as Track,
  { id: "t2", title: "Enter Sandman", artist: "Metallica", duration_secs: 332 } as Track,
  { id: "t3", title: "Battery", artist: "Metallica", duration_secs: 312 } as Track,
];

describe("totalOf / catTotal (#477)", () => {
  it("somme tous les groupes, radios/sources optionnels", () => {
    const r = results({
      tracks: { total: 3, items: tracks },
      albums: { total: 2, items: [] as never[] },
      radios: { total: 1, items: [] as never[] },
    });
    expect(totalOf(r)).toBe(6);
    expect(catTotal(r, "all")).toBe(6);
    expect(catTotal(r, "tracks")).toBe(3);
    expect(catTotal(r, "sources")).toBe(0);
  });
});

describe("effectiveCat (#477)", () => {
  it("retombe sur all si le groupe choisi est vide", () => {
    const r = results({ tracks: { total: 2, items: [] as never[] } });
    expect(effectiveCat(r, "albums")).toBe("all");
    expect(effectiveCat(r, "tracks")).toBe("tracks");
    expect(effectiveCat(r, "all")).toBe("all");
  });
});

describe("toTriple (#477)", () => {
  it("tracks/albums: titre+artiste+durée ; autres: name", () => {
    expect(toTriple("tracks", tracks[0])).toEqual({ titre: "Nothing Else Matters", artiste: "Metallica", duree: 367 });
    expect(toTriple("albums", { title: "Ride The Lightning", artist: "Metallica", duration_secs: 2600 } as never)).toEqual({ titre: "Ride The Lightning", artiste: "Metallica", duree: 2600 });
    expect(toTriple("radios", { name: "Metallica Radio" } as never)).toEqual({ titre: "Metallica Radio", artiste: "", duree: 0 });
  });
});

describe("sortBy (#477)", () => {
  const tr = (t: Track): Triple => toTriple("tracks", t);

  it("pertinence = ordre d'origine (copie, stable)", () => {
    const out = sortBy(tracks, "pertinence", tr);
    expect(out.map((t) => t.id)).toEqual(["t1", "t2", "t3"]);
    expect(out).not.toBe(tracks);
  });

  it("titre A→Z", () => {
    const out = sortBy(tracks, "titre", tr);
    expect(out.map((t) => t.title)).toEqual(["Battery", "Enter Sandman", "Nothing Else Matters"]);
  });

  it("artiste A→Z puis titre", () => {
    const mixed = [
      { id: "a", title: "Zeta", artist: "Beta" },
      { id: "b", title: "Alpha", artist: "Beta" },
      { id: "c", title: "Solo", artist: "Alpha" },
    ] as unknown as Track[];
    const out = sortBy(mixed, "artiste", tr);
    expect(out.map((t) => t.id)).toEqual(["c", "b", "a"]);
  });

  it("duree = décroissante", () => {
    const out = sortBy(tracks, "duree", tr);
    expect(out.map((t) => t.id)).toEqual(["t1", "t2", "t3"]);
  });
});

describe("formats (#477)", () => {
  const withFmt = [
    { format: { kind: "flac" } },
    { format: { kind: "mp3" } },
    { format: null },
    { format: { kind: "flac" } },
  ] as unknown as Track[];

  it("trackFormats = kinds uniques triés", () => {
    expect(trackFormats(withFmt)).toEqual(["flac", "mp3"]);
  });

  it("filterFormat all = copie identique ; sinon filtre sur le kind", () => {
    expect(filterFormat(withFmt, "all").length).toBe(4);
    expect(filterFormat(withFmt, "flac").length).toBe(2);
    expect(filterFormat(withFmt, "dsf").length).toBe(0);
  });
});

describe("withFormatQuery / extFmtOf (#552)", () => {
  it("ajoute, remplace et retire la query format", () => {
    expect(withFormatQuery("src://arc/item/KindOfBlue", "flac")).toBe("src://arc/item/KindOfBlue?format=flac");
    expect(withFormatQuery("src://arc/item/KindOfBlue?format=mp3", "flac")).toBe("src://arc/item/KindOfBlue?format=flac");
    expect(withFormatQuery("src://arc/item/KindOfBlue?format=flac", "")).toBe("src://arc/item/KindOfBlue");
    expect(withFormatQuery("src://arc/popular", "")).toBe("src://arc/popular");
  });
  it("extFmtOf déduit le chip de format du nom de fichier", () => {
    expect(extFmtOf("01 - So What.FLAC")).toBe("flac");
    expect(extFmtOf("track.mp3")).toBe("mp3");
    expect(extFmtOf("a/b/c.dsf")).toBe("dsf-dff");
    expect(extFmtOf("x.DFF")).toBe("dsf-dff");
    expect(extFmtOf("notes.txt")).toBe("txt");
    expect(extFmtOf("noext")).toBe("");
  });
});
