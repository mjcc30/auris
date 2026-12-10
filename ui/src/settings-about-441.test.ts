import { readFileSync } from "node:fs";

import { fileURLToPath } from "node:url";

import { describe, expect, it } from "vitest";

import uiPkg from "../package.json";

// #441 — section « À propos » dans Réglages (façon Nova) : version du binaire
// + tampon git, version de l'UI, lien vers l'updater existant, lien journaux.
// Contrat source (les comportements sont couverts par e2e/about.spec.ts).

const src = readFileSync(fileURLToPath(new URL("./views/Settings.tsx", import.meta.url)), "utf-8");

describe("section À propos des Réglages #441", () => {

  it("déclare une section dédiée « À propos »", () => {

    expect(src).toMatch(/title:\s*t\("À propos"\)/);
  });

  it("expose les 4 lignes : version binaire, version UI, mise à jour, journaux", () => {

    for (const key of ["about-version", "about-ui", "about-update", "about-logs"]) {
      expect(src).toContain(`key="${key}"`);
    }
  });

  it("la version de l'UI vient de package.json (pas de constante recopiée)", () => {

    expect(src).toMatch(/import\s+\w+\s+from\s+"\.\.\/\.\.\/package\.json"/);
    expect(uiPkg.version).toMatch(/^\d+\.\d+\.\d+$/);
  });

  it("les libellés de la section passent par t() (clés en.json auditées)", () => {

    expect(src).toContain("label={t(\"Version d'Auris\")}");
    expect(src).toContain("label={t(\"Version de l'interface\")}");
    expect(src).toContain('label={t("Mise à jour")}');
    expect(src).toContain('label={t("Journaux")}');
  });
});
