import { describe, expect, it } from "vitest";

import { fmtFormat, fmtPlaytime, liveOverride, nextRepeatMode, progressPct } from "./player";

describe("fmtPlaytime", () => {
  it("formate en h:mm:ss avec zéros devant", () => {
    expect(fmtPlaytime(0)).toBe("0:00:00");
    expect(fmtPlaytime(65)).toBe("0:01:05");
    expect(fmtPlaytime(3600)).toBe("1:00:00");
    expect(fmtPlaytime(4393042)).toBe("1220:17:22");
  });

  it("tronque les secondes partielles", () => {
    expect(fmtPlaytime(59.9)).toBe("0:00:59");
  });

  it("ramène les valeurs invalides à 0", () => {
    expect(fmtPlaytime(-5)).toBe("0:00:00");
    expect(fmtPlaytime(NaN)).toBe("0:00:00");
    expect(fmtPlaytime(Infinity)).toBe("0:00:00");
  });
});

describe("fmtFormat", () => {
  it("formate un PCM avec fréquence, bits et canaux", () => {
    expect(fmtFormat({ kind: "flac", sample_rate: 96000, bits: 24, channels: 2 })).toBe("flac · 96.0k · 24b · 2ch");
  });

  it("omet les champs absents", () => {
    expect(fmtFormat({ kind: "mp3" })).toBe("mp3");
    expect(fmtFormat({ kind: "aac", sample_rate: 44100 })).toBe("aac · 44.1k");
  });

  it("convertit le DSD en multiple de DSD64 basé sur 44,1 kHz", () => {
    expect(fmtFormat({ kind: "dsd", sample_rate: 2822400, channels: 2 })).toBe("DSD4096 · 2 ch");
    expect(fmtFormat({ kind: "dsd", sample_rate: 5644800 })).toBe("DSD8192 · 2 ch");
  });

  it("DSD hors multiple de 44,1 kHz → DSD0 (comportement historique conservé)", () => {
    expect(fmtFormat({ kind: "dsd", sample_rate: 3000000, channels: 2 })).toBe("DSD0 · 2 ch");
  });
});

describe("nextRepeatMode", () => {
  it("cycle off → all → one → off", () => {
    expect(nextRepeatMode("off")).toBe("all");
    expect(nextRepeatMode("all")).toBe("one");
    expect(nextRepeatMode("one")).toBe("off");
  });
});

describe("liveOverride", () => {
  it("le StreamTitle remplace le titre sur un flux live", () => {
    expect(liveOverride(true, "Radio Live — morceau X", "titre fichier")).toBe("Radio Live — morceau X");
  });

  it("sinon on garde le titre de la piste", () => {
    expect(liveOverride(false, "Radio Live", "titre fichier")).toBe("titre fichier");
    expect(liveOverride(true, null, "titre fichier")).toBe("titre fichier");
    expect(liveOverride(undefined, undefined, "titre fichier")).toBe("titre fichier");
  });
});

describe("progressPct", () => {
  it("calcule le pourcentage clampé entre 0 et 100", () => {
    expect(progressPct(30, 100)).toBe(30);
    expect(progressPct(150, 100)).toBe(100);
    expect(progressPct(-5, 100)).toBe(0);
  });

  it("renvoie 0 si durée inconnue ou flux live", () => {
    expect(progressPct(10, 0)).toBe(0);
    expect(progressPct(10, -1)).toBe(0);
    expect(progressPct(10, NaN)).toBe(0);
    expect(progressPct(10, 100, true)).toBe(0);
  });
});
