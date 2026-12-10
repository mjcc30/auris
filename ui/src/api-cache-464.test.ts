import { afterEach, describe, expect, it, vi } from "vitest";

import { api } from "./api";

function jsonRes(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });
}

// #464 : le drag & drop des sources appelle moveSourceTo puis refresh() -> api.sources().
// Le cache client « sources » (TTL 15 s) doit être invalidé par moveSourceTo, sinon la
// vue garde l'ancien ordre jusqu'à 15 s après le déplacement.
describe("api.sources — invalidation du cache par moveSourceTo (#464)", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("moveSourceTo bust le cache « sources » : le prochain api.sources() re-fetch", async () => {
    let sourcesCalls = 0;
    vi.stubGlobal("fetch", vi.fn(async (input: RequestInfo | URL) => {
      const url = String(input);
      if (url.endsWith("/move")) return jsonRes({ id: "b", order: ["b", "a"] });
      if (url === "/api/sources") {
        sourcesCalls++;
        return jsonRes([{ id: "a" }, { id: "b" }]);
      }
      return jsonRes({});
    }));

    const first = await api.sources();
    const cached = await api.sources(); // dans le TTL -> servi par le cache
    expect(sourcesCalls).toBe(1);
    expect(cached).toEqual(first);

    await api.moveSourceTo("b", 0);
    await api.sources(); // cache invalidé -> re-fetch réseau
    expect(sourcesCalls).toBe(2);
  });
});
