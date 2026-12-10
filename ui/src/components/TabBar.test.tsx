// Bottom tab bar façon Nova (#428) : 5 onglets, l'actif porte aria-current="page".
// Rendu via react-dom/server (markup statique) — pas besoin de DOM.

import { renderToStaticMarkup } from "react-dom/server";

import { describe, expect, it } from "vitest";

import { TabBar } from "./TabBar";

function renderBar(view: Parameters<typeof TabBar>[0]["view"]): string {
  // react-dom/server escapes apostrophes as &#x27;: decode before comparing.
  return renderToStaticMarkup(<TabBar view={view} setView={() => {}} />).replace(/&#x27;/g, "'");
}

describe("TabBar (#428 bottom tab bar)", () => {
  it("rend une nav de 5 onglets avec libellés", () => {
    const html = renderBar("home");
    expect(html).toContain('class="tabbar"');
    expect((html.match(/<button/g) || []).length).toBe(5);
    for (const label of ["Accueil", "Bibliothèque", "Parcourir", "File d'attente", "Réglages"]) {
      expect(html).toContain(label);
    }
  });

  it("marque l'onglet actif en classe + aria-current=\"page\" (un seul)", () => {
    const html = renderBar("browse");
    expect((html.match(/aria-current="page"/g) || []).length).toBe(1);
    expect(html).toMatch(/class="tab-item active"[^>]*aria-current="page"|aria-current="page"[^>]*class="tab-item active"/);
    // l'actif est « Parcourir » : le bouton actif contient le libellé Parcourir
    const activeBtn = html.match(/<button[^>]*tab-item active[^>]*>[\s\S]*?<\/button>/);
    expect(activeBtn?.[0]).toContain("Parcourir");
  });

  it("aucun aria-current quand la vue active n'est pas dans la barre (ex. radios)", () => {
    const html = renderBar("radios");
    expect(html).not.toContain("aria-current");
    expect(html).not.toContain("tab-item active");
  });
});
