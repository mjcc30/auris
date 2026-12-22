import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it, vi } from "vitest";

import type { Settings } from "../api";

import { SettingsView, StreamCacheRow } from "./Settings";

const sampleSettings = {
  playback: {
    volume_curve: "logarithmic",
    max_volume: 100,
    volume_mode: "software",
    gapless: true,
    stream_cache_enabled: true,
    crossfade_secs: 0,
    resampling: false,
    dsd_mode: "dop",
    sleep_timer: null,
    wake_time: null,
    eq: {
      enabled: false,
      bands: [31, 63, 125, 250, 500, 1000, 2000, 4000, 8000, 16000].map((freq_hz) => ({
        freq_hz,
        gain_db: 0,
      })),
    },
    loudness: false,
    loudness_target_lufs: -14,
    skip_ai: false,
    karaoke: false,
    karaoke_intensity: 70,
    automix: false,
    automix_max_secs: 8,
  },
  appearance: {
    theme: "dark",
    accent: "#D4AF37",
    language: "fr",
    background: null,
    theme_settings: {},
    text_scale: "default",
  },
  system: { device_name: "Auris Test" },
  network: {},
  sources: { metadata_discovery: true, health_check: false, stream_order: ["qobuz", "tidal", "archive", "youtube"] },
  lastfm: {},
  listenbrainz: {},
  discord: {},
  musicbrainz: {},
  spotify: {},
  bluetooth: { enabled: false, auto_connect: true, preferred: "" },
  camilla: {},
  plugins: { registry_url: "https://example.invalid/plugins.json" },
  themes: { registry_url: "https://example.invalid/themes.json" },
  modules: {
    flow: true,
    automix: true,
    sing: true,
    cover_flow: true,
    ai_badge: true,
    rich_presence: true,
    offline: true,
  },
  home: { quick_actions: [] },
} as unknown as Settings;

describe("StreamCacheRow & SettingsView (#578)", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("renders StreamCacheRow with and without stats", () => {
    const idleHtml = renderToStaticMarkup(
      <StreamCacheRow
        enabled={true}
        streamCache={null}
        busy={false}
        onToggle={() => {}}
        onClear={() => {}}
      />,
    );
    expect(idleHtml).toContain("Cache des flux Archive.org");
    expect(idleHtml).toContain("Vider le cache");

    const loadedHtml = renderToStaticMarkup(
      <StreamCacheRow
        enabled={false}
        streamCache={{
          enabled: false,
          bytes: 2048,
          files: 2,
          quota_bytes: 2 * 1024 * 1024 * 1024,
        }}
        busy={true}
        onToggle={() => {}}
        onClear={() => {}}
      />,
    );
    expect(loadedHtml).toContain("2 piste(s) en cache");
    expect(loadedHtml).toContain("…");
  });

  it("renders SettingsView loading and populated states", () => {
    vi.stubGlobal("window", { location: { origin: "http://localhost:3000" }, matchMedia: () => ({ matches: false }) });
    const emptyHtml = renderToStaticMarkup(
      <SettingsView
        settings={null}
        updateSettings={async () => {}}
        say={() => {}}
        refresh={async () => {}}
        packs={null}
        system={null}
      />,
    );
    expect(emptyHtml).toContain("Chargement");

    const fullHtml = renderToStaticMarkup(
      <SettingsView
        settings={sampleSettings}
        updateSettings={async () => {}}
        say={() => {}}
        refresh={async () => {}}
        packs={{ themes: [], locales: [] }}
        system={{
          name: "Auris",
          version: "0.9.0",
          git: "abc1234",
          build_time: "2026-12-14",
          os: "linux",
          arch: "x86_64",
          uptime_secs: 42,
          track_count: 10,
          source_count: 2,
          audio_device: null,
        }}
      />,
    );
    expect(fullHtml).toContain("Auris Test");
    expect(fullHtml).toContain("Système");
  });
});
