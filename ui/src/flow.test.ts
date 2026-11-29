import { describe, expect, it } from "vitest";
import { FLOW_MIN_TRACKS, FLOW_REFRESH_MS, shouldRefreshFlow } from "./flow";

describe("shouldRefreshFlow (#120)", () => {
  const now = 1_800_000_000_000; // ms
  const gen = (now - 2 * FLOW_REFRESH_MS) / 1000; // généré il y a 2 h

  it("refresh quand actif + en lecture + dernière génération > 1 h", () => {
    expect(shouldRefreshFlow({ active: true, playing: true, generatedAt: gen, now })).toBe(true);
  });

  it("ne refresh pas si inactif, en pause, ou génération récente", () => {
    expect(shouldRefreshFlow({ active: false, playing: true, generatedAt: gen, now })).toBe(false);
    expect(shouldRefreshFlow({ active: true, playing: false, generatedAt: gen, now })).toBe(false);
    expect(shouldRefreshFlow({ active: true, playing: true, generatedAt: now / 1000, now })).toBe(false);
    expect(shouldRefreshFlow({ active: true, playing: true, generatedAt: null, now })).toBe(false);
  });

  it("constantes : file d'au moins 20 titres, refresh horaire", () => {
    expect(FLOW_MIN_TRACKS).toBe(20);
    expect(FLOW_REFRESH_MS).toBe(3_600_000);
  });
});
