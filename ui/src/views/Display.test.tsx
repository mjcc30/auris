// Ambient glow behind the full-screen cover (#427), Volumio Nova style :
// the cover art is blurred and oversized behind the artwork, with a radial
// veil so the clock and titles stay readable. Rendered via
// react-dom/server (static markup) — no DOM needed.

import { renderToStaticMarkup } from "react-dom/server";

import { describe, expect, it } from "vitest";

import type { PlayerState, Track } from "../api";

import { DisplayView, dsdDetail, exclusiveLabel, isDirectOutput } from "./Display";

const track: Track = {
  id: "t1", title: "Titre", artist: "Artiste", album: "Album",
  album_artist: "Artiste", duration_secs: 3723, track_number: 1, disc_number: 1, year: 2024,
  genre: null, uri: "local://music/t1.flac", source_id: "local",
  format: { kind: "flac", sample_rate: 96000, bits: 24, channels: 2 },
  size_bytes: 214000000, has_cover: true,
};

const base: PlayerState = {
  status: "playing", current: track, position_secs: 61, duration_secs: 3723,
  volume: 80, muted: false, repeat: "off", shuffle: false, queue: [track], queue_index: 0,
  audio_device: "DAC USB", current_format: { kind: "flac", sample_rate: 96000, bits: 24, channels: 2 },
  max_volume: 100, volume_mode: "normal", output_mode: "local",
  output_backend: "cpal", is_live: false, stream_title: null,
};

function renderDisplay(state: PlayerState | null): string {
  return renderToStaticMarkup(
    <DisplayView state={state} act={async (fn) => { await fn().catch(() => {}); }} onExit={() => {}} />
  );
}

describe("DisplayView ambient glow (#427)", () => {
  it("renders a glow layer fed by the cover art when has_cover", () => {
    const html = renderDisplay(base);
    expect(html).toContain("display-glow");
    expect(html).toContain("/api/library/cover/t1");
    expect(html).toContain("display-veil");
  });

  it("renders no glow layer without a cover art", () => {
    const html = renderDisplay({ ...base, current: { ...track, has_cover: false } });
    expect(html).not.toContain("display-glow");
    expect(html).not.toContain("display-veil");
  });

  it("renders no glow layer when nothing is playing", () => {
    const html = renderDisplay({ ...base, current: null });
    expect(html).not.toContain("display-glow");
    expect(html).not.toContain("display-veil");
  });
});

describe("Signal path DSD rows (#794)", () => {
  it("describes each DSD mode", () => {
    expect(dsdDetail("dop", "exclusif")).toContain("DoP");
    expect(dsdDetail("pcm", "cpal")).toContain("PCM");
    expect(dsdDetail("native", "dsd-natif")).toContain("DSD_U32_BE");
    expect(dsdDetail("native", "dsd-natif")).toContain("sans DoP");
  });
  it("shows the DoP fallback when native is set but not the real output", () => {
    for (const b of ["exclusif", "cpal"]) {
      expect(dsdDetail("native", b)).not.toContain("sans DoP");
      expect(dsdDetail("native", b)).toContain("repli DoP");
    }
  });
  it("treats the native DSD backend as a direct output even when exclusive is false", () => {
    expect(isDirectOutput({ exclusive: false, output_backend: "dsd-natif" })).toBe(true);
    expect(isDirectOutput({ exclusive: true, output_backend: "exclusif" })).toBe(true);
    expect(isDirectOutput({ exclusive: false, output_backend: "cpal" })).toBe(false);
  });
  it("labels exclusivity by output backend", () => {
    expect(exclusiveLabel("dsd-natif")).toBe("ALSA direct");
    expect(exclusiveLabel("exclusif")).toBe("WASAPI exclusif");
    expect(exclusiveLabel("cpal")).toBe("WASAPI exclusif");
  });
});
