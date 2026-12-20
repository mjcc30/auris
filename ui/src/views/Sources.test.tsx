// #737/#479 — coverage of the Sources view (Spotify Connect card, #737) and
// the empty state. Restores the uxdx coverage ratchet (#479) diluted by #829:
// Sources.tsx had no unit test at all (0% vitest coverage).

import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import type { Source } from "../api";
import { Sources } from "./Sources";

const spotify = {
  id: "sp",
  name: "Spotify Connect",
  enabled: true,
  kind: "spotify",
  device_name: "Salon",
  username: "user@example.com",
  bitrate: 320,
} as unknown as Source;

const local = {
  id: "loc",
  name: "Ma musique",
  enabled: true,
  kind: "local",
  path: "/music",
} as unknown as Source;

const noop = () => {};
const refresh = async () => {};

describe("Sources view (#737 Spotify card)", () => {
  it("renders the Spotify card summary: device, username, bitrate", () => {
    const html = renderToStaticMarkup(<Sources sources={[spotify]} refresh={refresh} say={noop} />);
    expect(html).toContain("src-card");
    expect(html).toContain("Spotify Connect");
    expect(html).toContain("Salon");
    expect(html).toContain("user@example.com");
    expect(html).toContain("320 kbps");
  });

  it("shows credentials.json when there is no username but a credentials path", () => {
    const s = { ...spotify, username: "", credentials_path: "/tmp/creds.json" } as unknown as Source;
    const html = renderToStaticMarkup(<Sources sources={[s]} refresh={refresh} say={noop} />);
    expect(html).toContain("credentials.json");
    expect(html).not.toContain("user@example.com");
  });

  it("falls back to the default 320 kbps bitrate when missing", () => {
    const s = { ...spotify, bitrate: undefined } as unknown as Source;
    const html = renderToStaticMarkup(<Sources sources={[s]} refresh={refresh} say={noop} />);
    expect(html).toContain("320 kbps");
  });

  it("renders mixed sources and the empty state", () => {
    const html = renderToStaticMarkup(<Sources sources={[spotify, local]} refresh={refresh} say={noop} />);
    expect(html).toContain("Ma musique");
    expect(html).toContain("Spotify Connect");
    const empty = renderToStaticMarkup(<Sources sources={[]} refresh={refresh} say={noop} />);
    expect(empty).toContain("Aucune source configurée");
  });
});
