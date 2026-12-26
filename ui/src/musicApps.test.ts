import { describe, expect, it } from "vitest";
import { appHost, dlnaUrl, hasToken, mpdErrorText, subsonicUrl } from "./musicApps";

const at = (hostname: string, port = "3000", protocol = "http:") => ({ hostname, port, protocol });

describe("music apps addresses (#1087)", () => {
  it("shows the host the browser used", () => {
    expect(appHost("auris.local", "192.0.2.20")).toBe("auris.local");
    expect(appHost("192.0.2.30", "198.51.100.2")).toBe("192.0.2.30");
  });

  it("shows the LAN address instead of a loopback one", () => {
    for (const local of ["localhost", "127.0.0.1", "[::1]"]) {
      expect(appHost(local, "192.0.2.20")).toBe("192.0.2.20");
      expect(appHost(local, undefined)).toBe(local);
    }
  });

  it("gives the Subsonic server address without /rest, as apps expect it", () => {
    expect(subsonicUrl(at("localhost"), "192.0.2.20")).toBe("http://192.0.2.20:3000");
    expect(subsonicUrl(at("auris.tail.ts.net", "", "https:"), "192.0.2.20")).toBe("https://auris.tail.ts.net");
  });

  it("gives the DLNA description on the LAN, whatever a proxy shows", () => {
    expect(dlnaUrl("192.0.2.20", 3000)).toBe("http://192.0.2.20:3000/dlna/desc.xml");
  });

  it("brackets an IPv6 address of the server in a URL, not in the host field", () => {
    expect(dlnaUrl("fd00::20", 3000)).toBe("http://[fd00::20]:3000/dlna/desc.xml");
    expect(subsonicUrl(at("[::1]"), "::1")).toBe("http://[::1]:3000");
    expect(subsonicUrl(at("[fd00::20]"), "192.0.2.20")).toBe("http://[fd00::20]:3000");
    expect(appHost("localhost", "fd00::20")).toBe("fd00::20");
  });

  it("reads a masked token as set, an empty one as none", () => {
    expect(hasToken("********")).toBe(true);
    for (const none of [null, undefined, "", "  "]) expect(hasToken(none)).toBe(false);
  });

  it("says why MPD does not listen", () => {
    expect(mpdErrorText(null, 6600)).toBeNull();
    expect(mpdErrorText("port_in_use", 6601)).toContain("6601");
    expect(mpdErrorText("unavailable", 6601)).not.toBe(mpdErrorText("port_in_use", 6601));
  });
});
