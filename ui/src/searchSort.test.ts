// Tests unitaires des helpers de tri/filtrage de la page Recherche v2 (#477).

import { describe, expect, it } from "vitest";

import type { BrowseEntry, SearchResults, Source, Track } from "./api";
import {
  catTotal,
  effectiveCat,
  extFmtOf,
  filterFormat,
  groupEntriesBySource,
  sortBy,
  sourceRowLabel,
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

describe("groupEntriesBySource (#767)", () => {
  const sources: Source[] = [
    { id: "arc", name: "Internet Archive", enabled: true, kind: "archive" },
    { id: "dz", name: "Deezer · extraits 30 s", enabled: true, kind: "deezer" },
  ];
  const entry = (name: string, uri: string): BrowseEntry => ({
    name,
    uri,
    is_dir: false,
    size: null,
    format: null,
    is_audio: true,
  });

  it("groups interleaved entries by source keeping first-seen source order and item order", () => {
    const entries = [
      entry("Blue (Archive 1)", "src://arc/item/blue1"),
      entry("Blue (Deezer 1)", "src://dz/track/10"),
      entry("All I Want (Archive 2)", "src://arc/item/blue2"),
      entry("River (Deezer 2)", "src://dz/track/11"),
    ];
    const groups = groupEntriesBySource(entries, sources);
    expect(groups.map((g) => ({ id: g.id, name: g.name, icon: g.icon, names: g.items.map((e) => e.name) }))).toEqual([
      { id: "arc", name: "Internet Archive", icon: "archive", names: ["Blue (Archive 1)", "All I Want (Archive 2)"] },
      { id: "dz", name: "Deezer · extraits 30 s", icon: "deezer", names: ["Blue (Deezer 1)", "River (Deezer 2)"] },
    ]);
  });

  it("preserves sorted order inside each group when combined with sortBy", () => {
    const entries = [
      entry("River", "src://dz/track/11"),
      entry("All I Want", "src://dz/track/10"),
      entry("Carey", "src://arc/item/carey"),
    ];
    const sorted = sortBy(entries, "titre", (e) => toTriple("sources", e));
    const groups = groupEntriesBySource(sorted, sources);
    expect(groups.map((g) => g.id)).toEqual(["dz", "arc"]);
    expect(groups[0].items.map((e) => e.name)).toEqual(["All I Want", "River"]);
  });

  it("handles empty input, single source, unknown source, and non-src URI", () => {
    expect(groupEntriesBySource([], sources)).toEqual([]);
    const single = groupEntriesBySource([entry("One", "src://arc/item/1")], sources);
    expect(single).toHaveLength(1);
    const edge = groupEntriesBySource([entry("Unknown", "src://other/x"), entry("Web", "https://example.com/a.mp3")], sources);
    expect(edge.map((g) => ({ id: g.id, name: g.name, icon: g.icon }))).toEqual([
      { id: "other", name: "other", icon: "folder" },
      { id: "", name: "", icon: "folder" },
    ]);
  });
});

describe("sourceRowLabel (#833)", () => {
  const dir: BrowseEntry = { name: "Dossier", uri: "src://x/d/", is_dir: true, size: null, format: null, is_audio: false };
  const raw: BrowseEntry = { name: "Piste brute", uri: "src://x/t", is_dir: false, size: null, format: null, is_audio: true };
  const withMeta: BrowseEntry = {
    name: "Never Gonna Give You Up — Rick Astley (Deezer)", uri: "src://dz/track/1", is_dir: false, size: null,
    format: { kind: "codec", codec: "mp3" }, is_audio: true,
    meta: { title: "Never Gonna Give You Up", artist: "Rick Astley", album: "Whenever You Need Somebody", duration_secs: 213, track_number: null, year: null, external_url: "https://deezer.com/track/1" },
  };

  it("titre et sous-ligne depuis les meta de la source quand présents", () => {
    expect(sourceRowLabel(withMeta)).toEqual({
      title: "Never Gonna Give You Up",
      sub: "Rick Astley · Whenever You Need Somebody · 3:33",
    });
  });

  it("sans meta : nom de l'entrée, type « Piste » ou vide pour un dossier", () => {
    expect(sourceRowLabel(raw)).toEqual({ title: "Piste brute", sub: "Piste" });
    expect(sourceRowLabel(dir)).toEqual({ title: "Dossier", sub: "" });
  });

  it("meta aux champs vides : champs omis, repli sur le type", () => {
    const empty = { ...withMeta, meta: { title: "", artist: "", album: "", duration_secs: null, track_number: null, year: null, external_url: null } };
    expect(sourceRowLabel(empty)).toEqual({ title: "Never Gonna Give You Up — Rick Astley (Deezer)", sub: "Piste" });
    const partial = { ...withMeta, meta: { ...withMeta.meta!, album: "", duration_secs: null } };
    expect(sourceRowLabel(partial).sub).toBe("Rick Astley");
  });
});
