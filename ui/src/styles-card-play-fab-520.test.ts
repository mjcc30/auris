import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

// #520 — le bouton lecture en surimpression des pochettes (.cover::after,
// ajouté en #477) est retiré : redondant, car la carte entière est déjà le
// clic (et sur une carte d'album le clic ouvre la fiche, ne joue pas).
// Le cœur favori (.fav-heart) en surimpression, lui, reste.

const css = readFileSync(fileURLToPath(new URL("./styles.css", import.meta.url)), "utf-8");

describe("suppression du bouton lecture ::after des cartes (#520)", () => {
  it("aucun ::after décoratif sur la pochette des cartes", () => {
    expect(css).not.toMatch(/\.card[^{]*\.cover::after/);
  });

  it("le cœur favori en surimpression de la cover reste", () => {
    expect(css).toMatch(/\.cover \.fav-heart \{/);
  });
});
