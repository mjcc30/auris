// #737/#479 — coverage of the SourceModal Spotify tab (#737) and the exported
// formatTestResult helper. SourceModal.tsx had no unit test at all (0% vitest
// coverage), which diluted the uxdx coverage ratchet (#479) after #829.

import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import { makeSource, type Source } from "../api";
import { formatTestResult, SourceModal } from "./SourceModal";

const spotify = {
  id: "sp",
  name: "Spotify Connect",
  enabled: true,
  kind: "spotify",
  device_name: "Salon",
  username: "user@example.com",
  password: "secret",
  credentials_path: "",
  bitrate: 320,
  backend: "",
  alsa_device: "default",
  cache_dir: "",
} as unknown as Source;

const noop = () => {};
const refresh = async () => {};

describe("SourceModal (#737 Spotify tab)", () => {
  it("opens on the spotify tab when editing a spotify source and shows its fields", () => {
    const html = renderToStaticMarkup(
      <SourceModal source={spotify} sources={[spotify]} onClose={noop} refresh={refresh} say={noop} onProbe={noop} />,
    );
    expect(html).toContain("Spotify Connect via");
    expect(html).toContain("Nom de l&#x27;enceinte");
    expect(html).toContain('value="Salon"');
    expect(html).toContain('value="user@example.com"');
    expect(html).toContain('value="320"');
    expect(html).toContain('value="default"');
  });

  it("opens on the local tab when adding a new source", () => {
    const html = renderToStaticMarkup(
      <SourceModal source={null} sources={[]} onClose={noop} refresh={refresh} say={noop} onProbe={noop} />,
    );
    expect(html).not.toContain("Nom de l&#x27;enceinte");
  });

  it("makeSource builds the spotify payload (#737)", () => {
    const s = makeSource("sp", "Spotify Connect", "spotify", {
      device_name: "Salon",
      username: "u",
      password: "p",
      credentials_path: "",
      bitrate: 320,
      backend: "",
      alsa_device: "default",
      cache_dir: "",
    });
    expect(s.kind).toBe("spotify");
    expect(s.enabled).toBe(true);
    const fields = s as unknown as Record<string, unknown>;
    expect(fields.device_name).toBe("Salon");
    expect(fields.bitrate).toBe(320);
    expect(fields.alsa_device).toBe("default");
  });

  it("makeSource builds the spotifyprobe payload (#872)", () => {
    const s = makeSource("spp", "Spotify (30 s)", "spotifyprobe", {});
    expect(s.kind).toBe("spotifyprobe");
    expect(s.enabled).toBe(true);
  });

  it("shows the spotifyprobe description on its tab (#872)", () => {
    const probe = { id: "spp", name: "Spotify (30 s)", enabled: true, kind: "spotifyprobe" } as unknown as Source;
    const html = renderToStaticMarkup(
      <SourceModal source={probe} sources={[probe]} onClose={noop} refresh={refresh} say={noop} onProbe={noop} />,
    );
    expect(html).toContain("pages publiques open.spotify.com");
  });
});

describe("formatTestResult (#538)", () => {
  it("formats a pcm track result with bit depth and sample rate", () => {
    expect(formatTestResult({ track: "Blue", format: { kind: "pcm", sample_rate: 44100, bits: 16 } })).toBe(
      "Lecture OK — « Blue » (16 bits / 44.1 kHz)",
    );
  });

  it("omits the track and the format when absent", () => {
    expect(formatTestResult({ track: null, format: null })).toBe("Lecture OK ()");
  });

  it("ignores non-pcm formats", () => {
    expect(formatTestResult({ track: "Blue", format: { kind: "dsd" } })).toBe("Lecture OK — « Blue » ()");
  });
});
