// #1135: what a row of Browse shows of a track, and how an opened folder is named.
import { describe, expect, it } from "vitest";
import type { BrowseEntry } from "./api";
import { albumName, nameOf, pageTracks, rememberName, targetPath, trackLabel } from "./browseNames";

function track(name: string, meta?: Partial<NonNullable<BrowseEntry["meta"]>>, uri = "src://q/track/1"): BrowseEntry {
  return {
    name, uri, is_dir: false, size: null, format: null, is_audio: true,
    meta: meta && { title: "", artist: "", album: "", duration_secs: null, track_number: null, year: null, external_url: null, ...meta },
  };
}
const one = track("1. Ann — Song (03:20)", { title: "Song", artist: "Ann", album: "LP", duration_secs: 200, track_number: 1 });
const two = track("2. Ann — Other (04:00)", { title: "Other", artist: "Ann", album: "LP", track_number: 2 });

describe("pageTracks", () => {
  it("knows the shared album and that one artist plays every track", () => {
    expect(pageTracks([one, two])).toEqual({ manyArtists: false, album: "LP" });
  });
  it("says so when the artists or the albums differ", () => {
    const other = track("3. Bob — Tune", { title: "Tune", artist: "Bob", album: "EP" });
    expect(pageTracks([one, other])).toEqual({ manyArtists: true, album: null });
  });
  it("ignores folders and entries without a title", () => {
    const folder: BrowseEntry = { name: "x", uri: "src://q/album/x", is_dir: true, size: null, format: null, is_audio: false };
    expect(pageTracks([folder, track("v", { duration_secs: 3 })])).toEqual({ manyArtists: false, album: null });
  });
});

describe("trackLabel", () => {
  const album = pageTracks([one, two]);
  const mixed = { manyArtists: true, album: null };

  it("shows the number and the title, without the artist of every track", () => {
    expect(trackLabel(one, album)).toEqual({ title: "1. Song", artist: null, duration: "3:20" });
  });
  it("shows the artist when the tracks differ, and the number the list gives", () => {
    // a playlist: the position in the name, not the number in the album
    const e = track("7. Ann — Song (03:20)", { title: "Song", artist: "Ann", track_number: 2 });
    expect(trackLabel(e, mixed)).toEqual({ title: "7. Song", artist: "Ann", duration: null });
  });
  it("takes the number of the tags only on the page of one album", () => {
    const e = track("Ann — Song", { title: "Song", artist: "Ann", track_number: 4 });
    expect(trackLabel(e, album)?.title).toBe("4. Song");
    expect(trackLabel(e, mixed)?.title).toBe("Song");
  });
  it("shows no number 0", () => {
    expect(trackLabel(track("0. Ann — Song", { title: "Song", artist: "Ann" }), mixed)?.title).toBe("Song");
  });
  it("keeps the name without a title in the tags", () => {
    expect(trackLabel(track("Morceau.flac"), album)).toBeNull();
    expect(trackLabel(track("Chaîne — Titre", { duration_secs: 60 }), album)).toBeNull();
  });
  it("keeps a file name whole", () => {
    const file = track("01 - So What.flac", { title: "So What" }, "src://a/file/Kind/01 - So What.flac");
    expect(trackLabel(file, album)).toBeNull();
  });
});

describe("names of the folders opened", () => {
  it("finds the name again, with or without the last slash", () => {
    rememberName("src://q/album/abc/", "Dune — Hans Zimmer");
    expect(nameOf("src://q/album/abc")).toBe("Dune — Hans Zimmer");
    expect(nameOf("src://q/album/zzz")).toBeUndefined();
  });

  it("names an album page by its tracks when only its id is known, else keeps the id", () => {
    const seg = { name: "abc", uri: "src://q/album/abc" };
    expect(albumName(seg, "LP")).toBe("LP");
    expect(albumName(seg, null)).toBe("abc");
    expect(albumName({ name: "Dune — Hans Zimmer", uri: seg.uri }, "Dune")).toBe("Dune — Hans Zimmer");
    expect(albumName({ name: "LP", uri: "src://local/Ann/LP" }, "Other")).toBe("LP");
  });
});

describe("targetPath (#186)", () => {
  it("gives one crumb for an album or a playlist of an online service", () => {
    rememberName("src://q/album/k1", "Thriller — MJ");
    expect(targetPath("src://q/album/k1", "qobuz")).toEqual([{ name: "Thriller — MJ", uri: "src://q/album/k1" }]);
    expect(targetPath("src://t/playlist/u-1/", "tidal")).toEqual([{ name: "u-1", uri: "src://t/playlist/u-1/" }]);
  });
  it("keeps every folder of a file source, decoded", () => {
    expect(targetPath("src://nas/album/Best%20of", "smb")).toEqual([
      { name: "album", uri: "src://nas/album/" },
      { name: "Best of", uri: "src://nas/album/Best%20of" },
    ]);
  });
  it("is empty at the root", () => {
    expect(targetPath("src://q/", "qobuz")).toEqual([]);
  });
});
