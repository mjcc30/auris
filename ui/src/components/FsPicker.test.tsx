// #151 — FsPicker : la modale d'exploration de dossiers hôte affiche la barre
// de navigation et désactive « Choisir ce dossier » tant qu'aucun dossier
// n'est atteint (rendu statique : les effets ne tournent pas en SSR).

import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import { FsPicker } from "./FsPicker";

describe("FsPicker (#151)", () => {
  it("affiche le titre, les racines et un bouton « Choisir ce dossier » désactivé à vide", () => {
    const html = renderToStaticMarkup(<FsPicker initial="" onPick={() => {}} onClose={() => {}} say={() => {}} />);
    expect(html).toContain("Parcourir les dossiers");
    expect(html).toContain("Racines");
    expect(html).toContain("Choisir ce dossier");
    // aucune racine atteinte (path "" au démarrage) -> bouton désactivé
    expect(html).toMatch(/<button[^>]*disabled=""[^>]*>[\s\S]*?Choisir ce dossier/);
  });
});
