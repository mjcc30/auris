import { describe, expect, it } from "vitest";

import { actionsForStatus, canDelete, progressPct, STATUS_LABEL } from "./downloads";

describe("downloads (#116)", () => {
  it("STATUS_LABEL couvre tous les statuts", () => {
    const statuts = ["queued", "active", "paused", "done", "error", "cancelled"] as const;
    for (const s of statuts) expect(STATUS_LABEL[s]).toBeTruthy();
    expect(Object.keys(STATUS_LABEL)).toHaveLength(6);
  });

  it("actionsForStatus : pause/annuler tant que le job est en file ou actif", () => {
    expect(actionsForStatus("queued")).toEqual(["pause", "cancel"]);
    expect(actionsForStatus("active")).toEqual(["pause", "cancel"]);
    expect(actionsForStatus("paused")).toEqual(["resume", "cancel"]);
    expect(actionsForStatus("error")).toEqual(["retry"]);
    expect(actionsForStatus("done")).toEqual([]);
    expect(actionsForStatus("cancelled")).toEqual([]);
  });

  it("canDelete : faux pour un job en cours", () => {
    expect(canDelete("active")).toBe(false);
    expect(canDelete("queued")).toBe(false);
    expect(canDelete("paused")).toBe(true);
    expect(canDelete("done")).toBe(true);
    expect(canDelete("error")).toBe(true);
    expect(canDelete("cancelled")).toBe(true);
  });

  it("progressPct borne entre 0 et 100", () => {
    expect(progressPct(null)).toBe(0);
    expect(progressPct(undefined as unknown as null)).toBe(0);
    expect(progressPct(42.5)).toBe(42.5);
    expect(progressPct(250)).toBe(100);
    expect(progressPct(-3)).toBe(0);
    expect(progressPct(NaN)).toBe(0);
  });
});
