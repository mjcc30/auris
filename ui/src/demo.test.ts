// Tests du mode démo statique (#480) — preview GitHub Pages sans backend :
// demoFetch rejoue les réponses /api/* enregistrées (manifest.json généré par
// ui/e2e/record-mock.mjs), sert un PNG 1x1 pour les pochettes, répond 200 {}
// aux mutations et 404 aux GET non enregistrés.

import { describe, it, expect, vi, beforeEach, afterEach } from "vitest";

import { demoFetch, isDemo, isCoverPath, __clearDemoManifestCache } from "./demo";

const MANIFEST = {
  "GET /api/state": "GET_api_state.json",
  "GET /api/library/search": "GET_api_library_search.json",
  "GET /api/library/search?q=metallica": "GET_api_library_search_q_metallica.json",
  "DELETE /api/thing/x1": "DELETE_api_thing_x1.json",
};

const RECORDINGS: Record<string, unknown> = {
  "GET_api_state.json": { status: 200, contentType: "application/json", body: JSON.stringify({ player: "ok" }) },
  "GET_api_library_search.json": { status: 200, contentType: "application/json", body: JSON.stringify({ tracks: { items: [], total: 0 } }) },
  "GET_api_library_search_q_metallica.json": { status: 200, contentType: "application/json", body: JSON.stringify({ tracks: { items: [{ id: "s1" }], total: 1 } }) },
  "DELETE_api_thing_x1.json": { status: 204, contentType: "", body: "" },
};

function stubFetch() {
  const calls: string[] = [];
  vi.stubGlobal("fetch", async (input: unknown) => {
    const url = String(input);
    calls.push(url);
    const base = import.meta.env.BASE_URL ?? "/";
    if (url === `${base}__demo__/manifest.json`) return new Response(JSON.stringify(MANIFEST), { status: 200 });
    const file = url.startsWith(`${base}__demo__/`) ? url.slice(`${base}__demo__/`.length) : null;
    if (file && RECORDINGS[file]) return new Response(JSON.stringify(RECORDINGS[file]), { status: 200 });
    return new Response("not found", { status: 404 });
  });
  return calls;
}

beforeEach(() => { __clearDemoManifestCache(); });
afterEach(() => { vi.unstubAllGlobals(); });

describe("demo (#480)", () => {
  it("isDemo() est faux hors build VITE_DEMO=1", () => {
    expect(isDemo()).toBe(false);
  });

  it("isCoverPath reconnaît les pochettes/images", () => {
    expect(isCoverPath("/api/library/cover/t1")).toBe(true);
    expect(isCoverPath("/api/library/album_image/sa1")).toBe(true);
    expect(isCoverPath("/api/state")).toBe(false);
  });

  it("rejoue un GET enregistré (corps + statut + content-type)", async () => {
    stubFetch();
    const r = await demoFetch("/api/state");
    expect(r.status).toBe(200);
    expect(r.headers.get("content-type")).toBe("application/json");
    expect(await r.json()).toEqual({ player: "ok" });
  });

  it("préfère la clé exacte avec query string (search q=metallica)", async () => {
    stubFetch();
    const r = await demoFetch("/api/library/search?q=metallica");
    expect((await r.json()).tracks.total).toBe(1);
  });

  it("retombe sur la route sans query si la clé exacte manque", async () => {
    stubFetch();
    const r = await demoFetch("/api/library/search?q=donna");
    expect((await r.json()).tracks.total).toBe(0);
  });

  it("sert un PNG 1x1 transparent pour une pochette non enregistrée", async () => {
    stubFetch();
    const r = await demoFetch("/api/library/cover/t999");
    expect(r.status).toBe(200);
    expect(r.headers.get("content-type")).toBe("image/png");
    const buf = new Uint8Array(await r.arrayBuffer());
    expect(buf.length).toBeGreaterThan(20);
    expect([...buf.slice(0, 4)]).toEqual([0x89, 0x50, 0x4e, 0x47]); // signature PNG
  });

  it("répond 200 {} à toute mutation non enregistrée (lecture no-op)", async () => {
    stubFetch();
    const r = await demoFetch("/api/player/play", { method: "POST", body: "{}" });
    expect(r.status).toBe(200);
    expect(await r.json()).toEqual({});
  });

  it("répond 404 JSON à un GET non enregistré", async () => {
    stubFetch();
    const r = await demoFetch("/api/inconnu");
    expect(r.status).toBe(404);
    expect(await r.json()).toHaveProperty("error");
  });

  it("rejoue un 204 sans corps (DELETE enregistré)", async () => {
    stubFetch();
    const r = await demoFetch("/api/thing/x1", { method: "DELETE" });
    expect(r.status).toBe(204);
    expect(await r.text()).toBe("");
  });

  it("met en cache le manifest (un seul fetch)", async () => {
    const calls = stubFetch();
    await demoFetch("/api/state");
    await demoFetch("/api/state");
    const base = import.meta.env.BASE_URL ?? "/";
    expect(calls.filter((u) => u === `${base}__demo__/manifest.json`)).toHaveLength(1);
  });
});
