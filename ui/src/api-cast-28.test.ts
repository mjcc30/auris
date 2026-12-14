// Client API Chromecast (CastV2) — #28 : routes /api/cast/* appelées avec la
// bonne méthode, le bon body, et la réponse typée renvoyée telle quelle.

import { afterEach, describe, expect, it, vi } from "vitest";

import { api, type CastStatus, type PlayerState } from "./api";

function jsonRes(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });
}

const CAST_STATUS: CastStatus = {
  available: true,
  scanning: false,
  devices: [{ id: "manual:192.168.1.50:8009", name: "Salle TV", host: "192.168.1.50", port: 8009, model: "Chromecast Ultra", txt: [] }],
  active: null,
  log: [],
  error: null,
};

function stubFetch(playerState?: PlayerState) {
  const calls: { url: string; method: string; body: unknown }[] = [];
  vi.stubGlobal("fetch", vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input);
    calls.push({ url, method: init?.method ?? "GET", body: init?.body ? JSON.parse(String(init.body)) : undefined });
    if (url === "/api/cast/output" || url === "/api/cast/stop") return jsonRes(playerState ?? {});
    return jsonRes(CAST_STATUS);
  }));
  return calls;
}

describe("api cast — #28", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("GET /api/cast/devices renvoie le statut tel quel", async () => {
    const calls = stubFetch();
    const st = await api.castDevices();
    expect(st).toEqual(CAST_STATUS);
    expect(calls[0]).toMatchObject({ url: "/api/cast/devices", method: "GET" });
  });

  it("POST /api/cast/scan envoie {on}", async () => {
    const calls = stubFetch();
    await api.castScan(true);
    expect(calls[0]).toMatchObject({ url: "/api/cast/scan", method: "POST", body: { on: true } });
  });

  it("POST /api/cast/add envoie host + name/port optionnels", async () => {
    const calls = stubFetch();
    await api.castAdd("192.168.1.50", "Salle TV", 8009);
    expect(calls[0]).toMatchObject({ url: "/api/cast/add", method: "POST", body: { host: "192.168.1.50", name: "Salle TV", port: 8009 } });
    await api.castAdd("192.168.1.50");
    expect(calls[1].body).toEqual({ host: "192.168.1.50" });
  });

  it("POST connect/disconnect/output/stop : body {id} quand requis, PlayerState pour output/stop", async () => {
    const calls = stubFetch({ status: "playing" } as PlayerState);
    await api.castConnect("manual:192.168.1.50:8009");
    expect(calls[0]).toMatchObject({ url: "/api/cast/connect", method: "POST", body: { id: "manual:192.168.1.50:8009" } });
    await api.castDisconnect();
    expect(calls[1]).toMatchObject({ url: "/api/cast/disconnect", method: "POST", body: {} });
    const st = await api.castOutput("manual:192.168.1.50:8009");
    expect(calls[2]).toMatchObject({ url: "/api/cast/output", method: "POST", body: { id: "manual:192.168.1.50:8009" } });
    expect(st).toEqual({ status: "playing" });
    const st2 = await api.castStop();
    expect(calls[3]).toMatchObject({ url: "/api/cast/stop", method: "POST", body: {} });
    expect(st2).toEqual({ status: "playing" });
  });
});
