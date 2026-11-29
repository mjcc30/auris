import { describe, expect, it } from "vitest";

import { SMART_FIELDS, SMART_NUMERIC, SMART_OPS, smartFieldLabel, smartOpLabel, smartRulesSummary } from "./smart";

describe("smartFieldLabel / smartOpLabel", () => {
  it("libellent les champs et opérateurs connus", () => {
    expect(smartFieldLabel("title")).toBe("Titre");
    expect(smartFieldLabel("duration_secs")).toBe("Durée (secondes)");
    expect(smartOpLabel("gte")).toBe("est ≥");
    expect(smartOpLabel("contains")).toBe("contient");
  });

  it("retombent sur la valeur brute si inconnue", () => {
    expect(smartFieldLabel("champ_inconnu" as never)).toBe("champ_inconnu");
    expect(smartOpLabel("op_inconnue" as never)).toBe("op_inconnue");
  });
});

describe("constantes de cohérence", () => {
  it("SMART_NUMERIC ne contient que des champs existants", () => {
    const fields = new Set(SMART_FIELDS.map(([f]) => f));
    for (const f of SMART_NUMERIC) expect(fields.has(f)).toBe(true);
  });

  it("SMART_OPS couvre les 7 opérateurs", () => {
    expect(SMART_OPS.map(([op]) => op).sort()).toEqual(["contains", "eq", "gt", "gte", "lt", "lte", "ne"]);
  });
});

describe("smartRulesSummary", () => {
  it("résume les règles avec ET / OU, tri et limite", () => {
    const s = smartRulesSummary({
      match_all: true,
      rules: [
        { field: "genre", op: "eq", value: "Jazz" },
        { field: "year", op: "gte", value: 1970 },
      ],
      sort: { field: "year", desc: true },
      limit: 50,
    });
    expect(s).toBe("Genre est Jazz ET Année est ≥ 1970 · tri Année ↓ · limite 50");
  });

  it("utilise OU si match_all est faux et sans tri ni limite", () => {
    const s = smartRulesSummary({
      match_all: false,
      rules: [{ field: "artist", op: "contains", value: "Miles" }],
    });
    expect(s).toBe("Artiste contient Miles");
  });
});
