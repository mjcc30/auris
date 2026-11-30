import { describe, expect, it } from "vitest";

import { clampedSeek, clampedVolume, isEditableTarget, playerShortcut } from "./shortcuts";

describe("playerShortcut", () => {
  it("Espace = lecture/pause", () => {
    expect(playerShortcut(" ")).toEqual({ type: "toggle-play" });
  });

  it("flèches gauche/droite = seek ±10 s", () => {
    expect(playerShortcut("ArrowLeft")).toEqual({ type: "seek", delta: -10 });
    expect(playerShortcut("ArrowRight")).toEqual({ type: "seek", delta: 10 });
  });

  it("flèches haut/bas = volume ±5 %", () => {
    expect(playerShortcut("ArrowUp")).toEqual({ type: "volume", delta: 5 });
    expect(playerShortcut("ArrowDown")).toEqual({ type: "volume", delta: -5 });
  });

  it("M (maj ou min) = muet", () => {
    expect(playerShortcut("m")).toEqual({ type: "mute" });
    expect(playerShortcut("M")).toEqual({ type: "mute" });
  });

  it("les autres touches ne sont pas des raccourcis", () => {
    expect(playerShortcut("a")).toBeNull();
    expect(playerShortcut("Enter")).toBeNull();
    expect(playerShortcut("Escape")).toBeNull();
    expect(playerShortcut("Tab")).toBeNull();
  });
});

describe("isEditableTarget", () => {
  it("détecte les champs de saisie et le contenu éditable", () => {
    expect(isEditableTarget({ tagName: "INPUT" })).toBe(true);
    expect(isEditableTarget({ tagName: "textarea" })).toBe(true);
    expect(isEditableTarget({ tagName: "SELECT" })).toBe(true);
    expect(isEditableTarget({ tagName: "DIV", isContentEditable: true })).toBe(true);
  });

  it("laisse passer le reste (body, boutons, null)", () => {
    expect(isEditableTarget({ tagName: "BODY" })).toBe(false);
    expect(isEditableTarget({ tagName: "BUTTON" })).toBe(false);
    expect(isEditableTarget(null)).toBe(false);
    expect(isEditableTarget(undefined)).toBe(false);
    expect(isEditableTarget("string")).toBe(false);
  });
});

describe("clampedSeek", () => {
  it("borne à 0 et à la durée", () => {
    expect(clampedSeek(5, 321, -10)).toBe(0);
    expect(clampedSeek(315, 321, 10)).toBe(321);
    expect(clampedSeek(100, 321, 10)).toBe(110);
  });

  it("durée inconnue (live) : seule la borne 0 s'applique", () => {
    expect(clampedSeek(5, 0, -10)).toBe(0);
    expect(clampedSeek(100, 0, 10)).toBe(110);
  });
});

describe("clampedVolume", () => {
  it("borne dans [0, max]", () => {
    expect(clampedVolume(80, 100, 5)).toBe(85);
    expect(clampedVolume(98, 100, 5)).toBe(100);
    expect(clampedVolume(3, 100, -5)).toBe(0);
  });

  it("max <= 0 retombe sur 100", () => {
    expect(clampedVolume(99, 0, 5)).toBe(100);
  });
});
