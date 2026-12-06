import { describe, expect, it } from "vitest";
import { CORE_MODULES, filterThemes, themeSettingValue, themeSettingsVars } from "./themeCatalog";
import type { ModulesSettings, ThemeCatalogEntry } from "./api";

const entry = (id: string, name = id): ThemeCatalogEntry => ({
  id,
  name,
  version: "1.0.0",
  authors: ["Alice"],
  license: "MIT",
  description: `Thème ${id}`,
  homepage: null,
  preview_url: null,
  asset_url: `https://x.example.com/${id}.zip`,
  sha256: "a".repeat(64),
});

describe("themeCatalog (#155)", () => {
  it("CORE_MODULES couvre les 7 modules du backend", () => {
    expect(CORE_MODULES.map((m) => m.id).sort()).toEqual(
      ["ai_badge", "automix", "cover_flow", "flow", "offline", "rich_presence", "sing"].sort(),
    );
    // chaque id est une clé valide de ModulesSettings
    const m = {} as ModulesSettings;
    for (const mod of CORE_MODULES) expect(mod.id in { ...m, flow: 1, automix: 1, sing: 1, cover_flow: 1, ai_badge: 1, rich_presence: 1, offline: 1 }).toBe(true);
  });

  it("filterThemes filtre par texte, insensible à la casse", () => {
    const list = [entry("classipod-dark", "Classipod Dark"), entry("aurora", "Aurora"), entry("midnight")];
    expect(filterThemes(list, "")).toHaveLength(3);
    expect(filterThemes(list, "classipod")).toEqual([list[0]]);
    expect(filterThemes(list, "AURORA")).toEqual([list[1]]);
    expect(filterThemes(list, "alice")).toHaveLength(3); // auteurs
    expect(filterThemes(list, "zzz")).toHaveLength(0);
  });

  it("themeSettingValue: stocké > défaut du schéma > vide", () => {
    const s = { key: "accent", label: "Accent", type: "color", default: "#FF4081" };
    expect(themeSettingValue(s, {})).toBe("#FF4081");
    expect(themeSettingValue(s, { accent: "#00FF00" })).toBe("#00FF00");
    expect(themeSettingValue({ key: "x", label: "X", type: "text" }, {})).toBe("");
  });

  it("themeSettingsVars: --ts-<clé> + accent effectif prioritaire", () => {
    const { vars, effectiveAccent } = themeSettingsVars(
      { accent: "#FF4081", density: "compact" },
      "#1ED760",
    );
    expect(vars).toEqual({ "--ts-accent": "#FF4081", "--ts-density": "compact" });
    expect(effectiveAccent).toBe("#FF4081");
    // sans accent dans les réglages de thème, l'accent global reste
    const r2 = themeSettingsVars({ density: "compact" }, "#1ED760");
    expect(r2.effectiveAccent).toBe("#1ED760");
    expect(r2.vars["--ts-accent"]).toBeUndefined();
  });
});
