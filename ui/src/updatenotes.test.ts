import { describe, expect, it } from "vitest";

import { cleanInline, formatReleaseDate, parseReleaseNotes } from "./updatenotes";

// #496 — parseur pur des notes de release GitHub pour la modale
// « Avis de mise à jour » : blocs structurés (titres / puces / paragraphes),
// jamais de HTML injecté.

describe("parseReleaseNotes (#496)", () => {
  it("notes auto GitHub : titre, puces nettoyées, ligne « Full Changelog » ignorée", () => {
    const notes = [
      "## What's Changed",
      "* fix(ui): player bar mobile by @mjcc30 in https://github.com/mjcc30/auris/pull/471",
      "* feat(core): **gros** changement `avec_code` in https://github.com/mjcc30/auris/pull/472",
      "",
      "**Full Changelog**: https://github.com/mjcc30/auris/compare/v0.9.0...v0.9.1",
    ].join("\n");
    expect(parseReleaseNotes(notes)).toEqual([
      { kind: "heading", text: "What's Changed" },
      { kind: "bullet", text: "fix(ui): player bar mobile by @mjcc30" },
      { kind: "bullet", text: "feat(core): gros changement avec_code" },
    ]);
  });

  it("lignes `commit:` (nightly) ignorées, CRLF toléré, vide -> []", () => {
    expect(parseReleaseNotes("commit: 5dcccf01\r\n- fix cover url\r\n")).toEqual([
      { kind: "bullet", text: "fix cover url" },
    ]);
    expect(parseReleaseNotes("")).toEqual([]);
    expect(parseReleaseNotes("   \n \n")).toEqual([]);
  });

  it("lignes libres consécutives fusionnées en un paragraphe", () => {
    expect(parseReleaseNotes("ligne un\nligne deux\n\n- puce")).toEqual([
      { kind: "paragraph", text: "ligne un ligne deux" },
      { kind: "bullet", text: "puce" },
    ]);
  });

  it("puces -, * et + reconnues ; blocs vides filtrés", () => {
    expect(parseReleaseNotes("- a\n* b\n+ c\n-   ")).toEqual([
      { kind: "bullet", text: "a" },
      { kind: "bullet", text: "b" },
      { kind: "bullet", text: "c" },
    ]);
  });

  it("titres # à ###### reconnus", () => {
    expect(parseReleaseNotes("# A\n### B")).toEqual([
      { kind: "heading", text: "A" },
      { kind: "heading", text: "B" },
    ]);
  });
});

describe("cleanInline (#496)", () => {
  it("liens markdown [texte](url) -> texte, sans toucher aux _ des identifiants", () => {
    expect(cleanInline("voir [la PR](https://x.example/p/1) ici")).toBe("voir la PR ici");
    expect(cleanInline("move_source_to(id, to) inchangé")).toBe("move_source_to(id, to) inchangé");
    expect(cleanInline("**gras** et `code`")).toBe("gras et code");
  });
});

describe("formatReleaseDate (#496)", () => {
  it("ISO -> JJ/MM/AAAA (locale+timeZone injectables pour le test)", () => {
    expect(formatReleaseDate("2026-11-27T23:30:00Z", { locale: "fr-FR", timeZone: "UTC" })).toBe("27/11/2026");
    expect(formatReleaseDate("2026-12-12T10:00:00Z", { locale: "fr-FR", timeZone: "UTC" })).toBe("12/12/2026");
  });

  it("date invalide -> chaîne vide (pas de « Invalid Date » dans l'UI)", () => {
    expect(formatReleaseDate("pas une date")).toBe("");
    expect(formatReleaseDate("")).toBe("");
  });
});
