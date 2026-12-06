import { describe, expect, it } from "vitest";

import { isTextScale, TEXT_SCALE_FACTORS, TEXT_SCALE_LABELS, TEXT_SCALE_LEVELS, textScaleFactor } from "./textscale";

// #178 — réglage « Taille du texte » (Petit -> Plus grand) : niveaux, facteurs
// du --text-scale et repli sûr sur la taille par défaut.

describe("textscale (#178)", () => {
  it("4 niveaux ordonnés de Petit à Plus grand, chacun avec libellé et facteur", () => {
    expect([...TEXT_SCALE_LEVELS]).toEqual(["small", "default", "large", "xlarge"]);
    for (const lvl of TEXT_SCALE_LEVELS) {
      expect(TEXT_SCALE_LABELS[lvl].length).toBeGreaterThan(0);
      expect(TEXT_SCALE_FACTORS[lvl]).toBeGreaterThan(0);
    }
    expect(TEXT_SCALE_FACTORS.small).toBeLessThan(TEXT_SCALE_FACTORS.default);
    expect(TEXT_SCALE_FACTORS.default).toBe(1);
    expect(TEXT_SCALE_FACTORS.large).toBeGreaterThan(1);
    expect(TEXT_SCALE_FACTORS.xlarge).toBeGreaterThan(TEXT_SCALE_FACTORS.large);
  });

  it("textScaleFactor replie sur 1 si la valeur est inconnue ou absente", () => {
    expect(textScaleFactor("small")).toBe(0.9);
    expect(textScaleFactor("default")).toBe(1);
    expect(textScaleFactor("large")).toBe(1.15);
    expect(textScaleFactor("xlarge")).toBe(1.3);
    expect(textScaleFactor("huge")).toBe(1);
    expect(textScaleFactor("")).toBe(1);
    expect(textScaleFactor(undefined)).toBe(1);
    expect(textScaleFactor(null)).toBe(1);
  });

  it("isTextScale est sensible à la casse", () => {
    expect(isTextScale("large")).toBe(true);
    expect(isTextScale("Large")).toBe(false);
    expect(isTextScale("")).toBe(false);
  });
});
