import { describe, expect, it } from "vitest";

import { QA_HOME_MAX, qaDecode, qaEncode, qaToggle } from "./homeqa";

// #439 — quick actions épinglées sur l'Accueil (3 max), encodage `kind:id`,
// persistance dans settings.home.quick_actions.

describe("homeqa #439", () => {
  it("qaEncode/qaDecode aller-retour", () => {
    expect(qaEncode("source", "nas1")).toBe("source:nas1");
    expect(qaDecode("source:nas1")).toEqual({ kind: "source", id: "nas1" });
    expect(qaDecode("folder:src://nas1/Music/Jazz")).toEqual({ kind: "folder", id: "src://nas1/Music/Jazz" });
    expect(qaDecode("radio:radio-live")).toEqual({ kind: "radio", id: "radio-live" });
  });

  it("qaDecode rejette les entrées invalides", () => {
    expect(qaDecode("bogus:x")).toBeNull();
    expect(qaDecode("source:")).toBeNull();
    expect(qaDecode("nope")).toBeNull();
    expect(qaDecode("")).toBeNull();
  });

  it("qaToggle ajoute puis retire", () => {
    let r = qaToggle([], "source:a");
    expect(r).toEqual({ list: ["source:a"], added: true, full: false });
    r = qaToggle(r.list, "radio:r1");
    expect(r.list).toEqual(["source:a", "radio:r1"]);
    r = qaToggle(r.list, "source:a");
    expect(r).toEqual({ list: ["radio:r1"], added: false, full: false });
  });

  it(`qaToggle bloque au-delà de ${QA_HOME_MAX} (full, liste inchangée)`, () => {
    const full = ["source:a", "radio:r", "folder:src://x"];
    const r = qaToggle(full, "source:b");
    expect(r.full).toBe(true);
    expect(r.added).toBe(false);
    expect(r.list).toEqual(full);
    // retirer depuis une liste pleine reste possible
    expect(qaToggle(full, "radio:r").list).toEqual(["source:a", "folder:src://x"]);
  });
});
