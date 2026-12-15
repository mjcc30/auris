import { afterEach, describe, expect, it, vi } from "vitest";

import { api } from "./api";

function jsonRes(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "content-type": "application/json" },
  });
}

describe("api.streamCache / clearStreamCache (#578)", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("queries GET /api/stream-cache and DELETE /api/stream-cache", async () => {
    const calls: Array<{ url: string; method: string }> = [];
    vi.stubGlobal(
      "fetch",
      vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
        const url = String(input);
        const method = init?.method ?? "GET";
        calls.push({ url, method });
        return jsonRes({
          enabled: true,
          bytes: method === "DELETE" ? 0 : 2048,
          files: method === "DELETE" ? 0 : 1,
          quota_bytes: 2 * 1024 * 1024 * 1024,
        });
      }),
    );

    const status = await api.streamCache();
    expect(status.bytes).toBe(2048);
    expect(status.files).toBe(1);

    const cleared = await api.clearStreamCache();
    expect(cleared.bytes).toBe(0);
    expect(cleared.files).toBe(0);

    expect(calls).toEqual([
      { url: "/api/stream-cache", method: "GET" },
      { url: "/api/stream-cache", method: "DELETE" },
    ]);
  });
});
