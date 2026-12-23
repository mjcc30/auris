import { describe, expect, it } from "vitest";

import { ACCENT_PRESETS, bugReportUrl, cl, contrastRatio, luminance, onAccentFor, shade, slugify, titleCellClass } from "./text";

describe("titleCellClass (#902)", () => {
  it("lets only a title with an unbroken word break inside it", () => {
    expect(titleCellClass("Another fairly long title, with ordinary words")).toBe("cell-title");
    expect(titleCellClass("01_artist_-_untagged_file_name.flac")).toBe("cell-title long-word");
    expect(titleCellClass(`Fifteen ${"a".repeat(15)}`)).toBe("cell-title");
    expect(titleCellClass(`Sixteen ${"a".repeat(16)}`)).toBe("cell-title long-word");
  });
});

describe("slugify", () => {
  it("normalise un nom de source en identifiant", () => {
    expect(slugify("Ma Musique NAS!")).toBe("ma-musique-nas");
    expect(slugify("Déjà là")).toBe("deja-la");
  });

  it("retombe sur « source » si tout est filtré", () => {
    expect(slugify("!!!")).toBe("source");
    expect(slugify("")).toBe("source");
  });
});

describe("cl (pluriel)", () => {
  it("choisit singulier ou pluriel", () => {
    expect(cl(1, "titre", "titres")).toBe("1 titre");
    expect(cl(0, "titre", "titres")).toBe("0 titres");
    expect(cl(42, "album", "albums")).toBe("42 albums");
  });
});

describe("shade", () => {
  it("éclaircit / assombrit une couleur hex", () => {
    expect(shade("#000000", 255)).toBe("#ffffff");
    expect(shade("#ffffff", -255)).toBe("#000000");
    expect(shade("#1ed760", 0)).toBe("#1ed760");
  });

  it("clamp à 255 et accepte sans #", () => {
    expect(shade("#ffffff", 10)).toBe("#ffffff");
    expect(shade("ff0000", 0)).toBe("#ff0000");
  });

  it("retourne l'entrée telle quelle si invalide", () => {
    expect(shade("pas-une-couleur", 10)).toBe("pas-une-couleur");
  });
});

describe("contraste WCAG (#216)", () => {
  it("luminance : noir = 0, blanc = 1", () => {
    expect(luminance("#000000")).toBeCloseTo(0, 5);
    expect(luminance("#ffffff")).toBeCloseTo(1, 5);
  });

  it("contrastRatio : identique = 1, noir/blanc = 21", () => {
    expect(contrastRatio("#123456", "#123456")).toBeCloseTo(1, 5);
    expect(contrastRatio("#000000", "#ffffff")).toBeCloseTo(21, 1);
  });

  it("onAccentFor choisit l'ink >= 4.5:1 (vert Spotify -> noir, bleu iPod -> blanc)", () => {
    expect(onAccentFor("#1ed760")).toBe("#000000");
    expect(onAccentFor("#2f6fd0")).toBe("#ffffff");
    expect(contrastRatio("#2f6fd0", onAccentFor("#2f6fd0"))).toBeGreaterThanOrEqual(4.5);
    expect(contrastRatio("#1ed760", onAccentFor("#1ed760"))).toBeGreaterThanOrEqual(4.5);
    expect(contrastRatio("#ffd600", onAccentFor("#ffd600"))).toBeGreaterThanOrEqual(4.5);
  });
});

describe("bugReportUrl", () => {
  it("pré-remplit le template bug_report avec version, OS et DAC", () => {
    const url = bugReportUrl({ name: "a", version: "0.8.0", git: "v0.8.0-3-gabc1234", build_time: "2026-11-30 21:00 UTC", os: "Linux 6.1", arch: "x86_64", uptime_secs: 1, track_count: 0, source_count: 0, audio_device: "USB DAC" });
    expect(url).toContain("template=bug_report.yml");
    expect(url).toContain("version=0.8.0+%28v0.8.0-3-gabc1234%2C"); // version + commit (#192)
    expect(url).toContain("Raspberry+Pi+OS+%2F+Debian+%2F+Ubuntu+%28Linux%29"); // URLSearchParams encode les espaces en +
    expect(url).toContain("dac=USB+DAC");
  });

  it("gère l'absence de system info", () => {
    const url = bugReportUrl(null);
    expect(url).toContain("version=inconnue");
    expect(url).not.toContain("dac=");
  });
});

describe("presets d'accent (#431 — preset « mint » Nova) — WCAG AA verrouillé", () => {
  it("inclut le vert « mint » de Nova #51b289", () => {
    expect(ACCENT_PRESETS).toContain("#51b289");
  });

  it("chaque preset : >= 3:1 sur le fond sombre (icônes/focus) et ink >= 4.5:1 (boutons primaires)", () => {
    for (const c of ACCENT_PRESETS) {
      expect(contrastRatio(c, "#121212"), `${c} vs #121212 < 3:1`).toBeGreaterThanOrEqual(3);
      expect(contrastRatio(onAccentFor(c), c), `${c} avec son ink < 4.5:1`).toBeGreaterThanOrEqual(4.5);
    }
  });

  it("le mint #51b289 passe aussi comme texte sur fond sombre (>= 4.5:1, utilisé pour la piste en cours)", () => {
    expect(contrastRatio("#51b289", "#121212")).toBeGreaterThanOrEqual(4.5);
  });
});
