import { describe, expect, it } from "vitest";

import type { Track } from "./api";
import { autoMixUris, playFromIndex, queueRemaining, shouldAutoMix } from "./queue";

function tr(id: string, uri = `auris://local/${id}`): Track {
  return {
    id,
    title: `Titre ${id}`,
    artist: "Artiste",
    album: "Album",
    album_artist: "Artiste",
    duration_secs: 180,
    track_number: 1,
    disc_number: 1,
    year: 2026,
    genre: null,
    uri,
    source_id: "local",
    format: null,
    size_bytes: null,
    has_cover: false,
  };
}

describe("queueRemaining", () => {
  it("compte les titres après l'index en cours", () => {
    const q = [tr("a"), tr("b"), tr("c"), tr("d"), tr("e")];
    expect(queueRemaining(q, 0)).toBe(4);
    expect(queueRemaining(q, 2)).toBe(2);
    expect(queueRemaining(q, 4)).toBe(0);
  });

  it("file vide ou index dernier → 0", () => {
    expect(queueRemaining([], 0)).toBe(-1);
    expect(queueRemaining([tr("a")], 0)).toBe(0);
  });
});

describe("shouldAutoMix", () => {
  const base = {
    autoMix: true,
    current: tr("cur"),
    isLive: false,
    queue: [tr("cur"), tr("next")],
    queueIndex: 0,
    lastMixId: null,
  };

  it("se déclenche quand ≤ 1 titre reste après la piste en cours", () => {
    expect(shouldAutoMix(base)).toBe(true);
    expect(shouldAutoMix({ ...base, queue: [tr("cur")], queueIndex: 0 })).toBe(true);
  });

  it("ne se déclenche pas s'il reste plus d'un titre", () => {
    const q = [tr("cur"), tr("a"), tr("b"), tr("c")];
    expect(shouldAutoMix({ ...base, queue: q, queueIndex: 0 })).toBe(false);
  });

  it("ne se déclenche pas si mix auto coupé, pas de piste, ou flux live", () => {
    expect(shouldAutoMix({ ...base, autoMix: false })).toBe(false);
    expect(shouldAutoMix({ ...base, current: null })).toBe(false);
    expect(shouldAutoMix({ ...base, current: undefined })).toBe(false);
    expect(shouldAutoMix({ ...base, isLive: true })).toBe(false);
  });

  it("ne se déclenche qu'une fois par piste (lastMixId)", () => {
    expect(shouldAutoMix({ ...base, lastMixId: "cur" })).toBe(false);
    expect(shouldAutoMix({ ...base, lastMixId: "autre" })).toBe(true);
  });
});

describe("autoMixUris", () => {
  it("garde les URIs non vides et exclut la piste en cours", () => {
    const cur = tr("cur", "auris://local/cur");
    const mix = [tr("m1"), { ...tr("m2"), uri: "" }, cur, tr("m3")];
    expect(autoMixUris(mix, cur.uri)).toEqual(["auris://local/m1", "auris://local/m3"]);
  });

  it("rien à ajouter si tout est vide ou identique à la piste en cours", () => {
    expect(autoMixUris([], "auris://x")).toEqual([]);
    expect(autoMixUris([{ ...tr("c"), uri: "auris://x" }], "auris://x")).toEqual([]);
    expect(autoMixUris([tr("a")], undefined)).toEqual(["auris://local/a"]);
  });
});

describe("playFromIndex", () => {
  it("tronque la file au rang cliqué", () => {
    const q = [tr("a"), tr("b"), tr("c")];
    expect(playFromIndex(q, 2).map((t) => t.id)).toEqual(["c"]);
    expect(playFromIndex(q, 0)).toHaveLength(3);
  });

  it("ne modifie pas la file d'origine", () => {
    const q = [tr("a"), tr("b")];
    playFromIndex(q, 1);
    expect(q).toHaveLength(2);
  });
});
