import { describe, expect, it } from "vitest";

import { fmtAlbum, fmtFormat, fmtPcmKbps, fmtPlaytime, hasBitDepth, liveOverride, nextRepeatMode, progressPct, searchRowFormat, trackCover } from "./player";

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
  it("affiche codec, bits et fréquence pour un codec sans perte (#727)", () => {
    expect(fmtFormat({ kind: "pcm", codec: "flac", sample_rate: 96000, bits: 24, channels: 2 })).toBe("FLAC · 24 bits / 96 kHz");
    expect(fmtFormat({ kind: "pcm", codec: "alac", sample_rate: 96000, bits: 24 })).toBe("ALAC · 24 bits / 96 kHz");
    expect(fmtFormat({ kind: "pcm", codec: "wav", sample_rate: 192000, bits: 24 })).toBe("WAV · 24 bits / 192 kHz");
  });
  it("sans codec ou codec inconnu, l'affichage historique est inchangé (#727)", () => {
    expect(fmtFormat({ kind: "pcm", sample_rate: 96000, bits: 24, channels: 2 })).toBe("pcm · 96.0k · 24b · 2ch");
    expect(fmtFormat({ kind: "pcm", codec: "other", sample_rate: 96000, bits: 24 })).toBe("pcm · 96.0k · 24b");
  });
  it("formate un PCM avec fréquence, bits et canaux", () => {
    expect(fmtFormat({ kind: "flac", sample_rate: 96000, bits: 24, channels: 2 })).toBe("flac · 96.0k · 24b · 2ch");
  });

  it("omet les champs absents", () => {
    expect(fmtFormat({ kind: "mp3" })).toBe("mp3");
    expect(fmtFormat({ kind: "aac", sample_rate: 44100 })).toBe("aac · 44.1k");
  });

  it("names the DSD rate from its frequency in Hz (#754)", () => {
    expect(fmtFormat({ kind: "dsd", sample_rate: 2822400, channels: 2 })).toBe("DSD64 · 2 ch");
    expect(fmtFormat({ kind: "dsd", sample_rate: 5644800 })).toBe("DSD128 · 2 ch");
    expect(fmtFormat({ kind: "dsd", sample_rate: 11289600 })).toBe("DSD256 · 2 ch");
    expect(fmtFormat({ kind: "dsd", sample_rate: 22579200 })).toBe("DSD512 · 2 ch");
  });

  it("DSD outside a 44.1 kHz multiple → plain DSD", () => {
    expect(fmtFormat({ kind: "dsd", sample_rate: 3000000, channels: 2 })).toBe("DSD · 2 ch");
  });

  it("variante « codec » (#833) : affiche le codec seul, jamais un badge vide", () => {
    // Deezer (extrait mp3) et archive.org (codec déduit de l'extension) connaissent
    // le codec sans ouvrir le flux : { kind: "codec", codec: "mp3" }.
    expect(fmtFormat({ kind: "codec", codec: "mp3" })).toBe("MP3");
    expect(fmtFormat({ kind: "codec", codec: "flac" })).toBe("FLAC");
    expect(fmtFormat({ kind: "codec", codec: "ogg" })).toBe("OGG");
    // Repli défensif : codec absent -> « — », jamais le littéral « codec ».
    expect(fmtFormat({ kind: "codec" })).toBe("—");
  });
});

describe("hasBitDepth (#1209)", () => {
  it("vrai pour les codecs PCM sans perte, la liste de bit_depth (serialize.rs)", () => {
    for (const codec of ["flac", "alac", "wav", "aiff", "ape", "wv"]) {
      expect(hasBitDepth(codec)).toBe(true);
    }
  });
  it("faux pour les codecs avec perte : les bits affichés sont ceux du décodeur", () => {
    for (const codec of ["aac", "mp3", "ogg", "opus", "wma", "dsd"]) {
      expect(hasBitDepth(codec)).toBe(false);
    }
  });
  it("faux sans codec ou avec le codec « other »", () => {
    expect(hasBitDepth(undefined)).toBe(false);
    expect(hasBitDepth(null)).toBe(false);
    expect(hasBitDepth("other")).toBe(false);
  });
});

describe("fmtFormat, codecs avec perte (#1209)", () => {
  it("codec et fréquence suffisent, jamais de bits", () => {
    expect(fmtFormat({ kind: "pcm", codec: "aac", sample_rate: 44100, bits: 16 })).toBe("AAC · 44.1 kHz");
    expect(fmtFormat({ kind: "pcm", codec: "mp3", sample_rate: 44100, bits: 16 })).toBe("MP3 · 44.1 kHz");
    expect(fmtFormat({ kind: "pcm", codec: "ogg", sample_rate: 48000, bits: 16 })).toBe("OGG · 48 kHz");
    expect(fmtFormat({ kind: "pcm", codec: "opus", sample_rate: 48000, bits: 16 })).toBe("OPUS · 48 kHz");
    expect(fmtFormat({ kind: "pcm", codec: "wma", sample_rate: 44100, bits: 16 })).toBe("WMA · 44.1 kHz");
  });
  it("DSD, sans codec et « other » inchangés", () => {
    expect(fmtFormat({ kind: "dsd", sample_rate: 2822400, channels: 2 })).toBe("DSD64 · 2 ch");
    expect(fmtFormat({ kind: "pcm", sample_rate: 96000, bits: 24, channels: 2 })).toBe("pcm · 96.0k · 24b · 2ch");
    expect(fmtFormat({ kind: "pcm", codec: "other", sample_rate: 96000, bits: 24 })).toBe("pcm · 96.0k · 24b");
  });
});

describe("searchRowFormat (#1209)", () => {
  it("no format: null, the row keeps « Piste »", () => {
    expect(searchRowFormat(null)).toBeNull();
    expect(searchRowFormat(undefined)).toBeNull();
  });
  it("lossless or unknown codec: bits and rate, as before", () => {
    expect(searchRowFormat({ kind: "pcm", codec: "flac", sample_rate: 96000, bits: 24, channels: 2 })).toBe("24 bits / 96 kHz");
    expect(searchRowFormat({ kind: "pcm", sample_rate: 44100, bits: 16, channels: 2 })).toBe("16 bits / 44 kHz");
    expect(searchRowFormat({ kind: "pcm", codec: "other", sample_rate: 44100, bits: 16 })).toBe("16 bits / 44 kHz");
  });
  it("pcm without a sample rate: 0 kHz, never NaN", () => {
    expect(searchRowFormat({ kind: "pcm", codec: "flac", bits: 24 })).toBe("24 bits / 0 kHz");
  });
  it("lossy codec: the fmtFormat label, never « Piste » nor bits", () => {
    expect(searchRowFormat({ kind: "pcm", codec: "aac", sample_rate: 44100, bits: 16 })).toBe("AAC · 44.1 kHz");
    expect(searchRowFormat({ kind: "pcm", codec: "opus", sample_rate: 48000, bits: 32 })).toBe("OPUS · 48 kHz");
    expect(searchRowFormat({ kind: "pcm", codec: "wma", sample_rate: 44100, bits: 16 })).toBe("WMA · 44.1 kHz");
  });
  it("dsd and codec-only entries keep « Piste » (null), as before", () => {
    expect(searchRowFormat({ kind: "dsd", sample_rate: 2822400, channels: 2 })).toBeNull();
    expect(searchRowFormat({ kind: "codec", codec: "mp3" })).toBeNull();
  });
});

describe("fmtAlbum", () => {
  it("album vide, absent ou « Album inconnu » → « — » (#833)", () => {
    expect(fmtAlbum("")).toBe("—");
    expect(fmtAlbum(null)).toBe("—");
    expect(fmtAlbum(undefined)).toBe("—");
    expect(fmtAlbum("Album inconnu")).toBe("—");
  });

  it("album connu inchangé", () => {
    expect(fmtAlbum("Blue")).toBe("Blue");
    expect(fmtAlbum("Metallica (Black Album)")).toBe("Metallica (Black Album)");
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

describe("fmtPcmKbps (#123 honest lossless)", () => {
  it("calcule le débit PCM stéréo réel", () => {
    expect(fmtPcmKbps({ kind: "flac", sample_rate: 44100, bits: 16, channels: 2 })).toBe("1411 kbps (FLAC 44.1 kHz/16 bits)");
    expect(fmtPcmKbps({ kind: "flac", sample_rate: 96000, bits: 24, channels: 2 })).toBe("4608 kbps (FLAC 96 kHz/24 bits)");
    expect(fmtPcmKbps({ kind: "wav", sample_rate: 192000, bits: 24, channels: 2 })).toBe("9216 kbps (WAV 192 kHz/24 bits)");
  });

  it("prend en compte les canaux au-delà du stéréo", () => {
    expect(fmtPcmKbps({ kind: "flac", sample_rate: 48000, bits: 24, channels: 6 })).toBe("6912 kbps (FLAC 48 kHz/24 bits)");
  });

  it("defaults to 2 channels when channels is absent", () => {
    expect(fmtPcmKbps({ kind: "flac", sample_rate: 44100, bits: 16 })).toBe("1411 kbps (FLAC 44.1 kHz/16 bits)");
  });

  it("donne l'équivalent kbps pour le DSD", () => {
    expect(fmtPcmKbps({ kind: "dsd", sample_rate: 2822400, bits: 1, channels: 2 })).toBe("5645 kbps (DSD64)");
    expect(fmtPcmKbps({ kind: "dsd", sample_rate: 5644800, channels: 2 })).toBe("11290 kbps (DSD128)");
    expect(fmtPcmKbps({ kind: "dsd", sample_rate: 11289600, channels: 2 })).toBe("22579 kbps (DSD256)");
  });

  it("DSD under a 44.1 kHz multiple: plain DSD, no multiplier", () => {
    expect(fmtPcmKbps({ kind: "dsd", sample_rate: 10000, channels: 2 })).toBe("20 kbps (DSD)");
  });

  it("retourne null sans fréquence ou sans profondeur", () => {
    expect(fmtPcmKbps(null)).toBeNull();
    expect(fmtPcmKbps(undefined)).toBeNull();
    expect(fmtPcmKbps({ kind: "mp3" })).toBeNull();
    expect(fmtPcmKbps({ kind: "aac", sample_rate: 44100, channels: 2 })).toBeNull();
  });

  it("null pour un codec avec perte : le débit PCM du décodeur ne le décrit pas (#1209)", () => {
    expect(fmtPcmKbps({ kind: "pcm", codec: "aac", sample_rate: 44100, bits: 16, channels: 2 })).toBeNull();
    expect(fmtPcmKbps({ kind: "pcm", codec: "mp3", sample_rate: 44100, bits: 16, channels: 2 })).toBeNull();
    expect(fmtPcmKbps({ kind: "pcm", codec: "opus", sample_rate: 48000, bits: 16, channels: 2 })).toBeNull();
  });

  it("sans codec, « other » ou codec sans perte, le calcul historique est inchangé (#1209)", () => {
    expect(fmtPcmKbps({ kind: "pcm", sample_rate: 44100, bits: 16, channels: 2 })).toBe("1411 kbps (PCM 44.1 kHz/16 bits)");
    expect(fmtPcmKbps({ kind: "pcm", codec: "other", sample_rate: 44100, bits: 16, channels: 2 })).toBe("1411 kbps (PCM 44.1 kHz/16 bits)");
    expect(fmtPcmKbps({ kind: "pcm", codec: "flac", sample_rate: 44100, bits: 16, channels: 2 })).toBe("1411 kbps (PCM 44.1 kHz/16 bits)");
  });
});

describe("trackCover (#714)", () => {
  it("pochette embarquée, sinon celle de la source, sinon rien", () => {
    expect(trackCover({ id: "t1", uri: "src://local1/a.flac", has_cover: true })).toBe("/api/library/cover/t1");
    expect(trackCover({ id: "t2", uri: "src://q1/track/77", has_cover: false })).toBe("/api/browse/cover?uri=src%3A%2F%2Fq1%2Ftrack%2F77");
    expect(trackCover({ id: "t3", uri: "https://radio.example/stream", has_cover: false })).toBeNull();
  });

  it("pochette distante portée par la piste elle-même (#870, liens Spotify)", () => {
    // une piste spotify: n'a ni pochette embarquée ni route de source :
    // seule l'URL lue sur open.spotify.com peut l'afficher
    expect(trackCover({ id: "sp1", uri: "spotify:track:abc", has_cover: false, cover_url: "https://i.scdn.co/image/ab67616d0000b273" })).toBe("https://i.scdn.co/image/ab67616d0000b273");
    // la cover_url passe avant la pochette embarquée et la route de source
    expect(trackCover({ id: "t4", uri: "src://local1/a.flac", has_cover: true, cover_url: "https://i.scdn.co/image/x" })).toBe("https://i.scdn.co/image/x");
    // absente ou vide : comportement inchangé
    expect(trackCover({ id: "sp2", uri: "spotify:track:abc", has_cover: false })).toBeNull();
    expect(trackCover({ id: "sp3", uri: "spotify:track:abc", has_cover: false, cover_url: null })).toBeNull();
    expect(trackCover({ id: "sp4", uri: "spotify:track:abc", has_cover: false, cover_url: "" })).toBeNull();
  });
});
