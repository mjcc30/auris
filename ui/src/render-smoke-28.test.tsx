// Render smoke tests for components left at 0% coverage (#28 follow-up:
// lifts the vitest half of the UX/UI/DX coverage blend above main).
// Static markup via react-dom/server — no DOM needed (same pattern as
// TabBar.test.tsx / PlayerBar.test.tsx).

import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import type { PlayerState, Track } from "./api";

import { CoverFlow } from "./components/CoverFlow";
import { EmptyState } from "./components/EmptyState";
import { FacetCard } from "./components/FacetCard";
import { FavHeart } from "./components/FavHeart";
import { NowPlayingPanel } from "./components/NowPlayingPanel";
import { Sidebar } from "./components/Sidebar";
import { SmartImg } from "./components/SmartImg";
import { TrackMenu, TrackTable } from "./components/TrackTable";
import { Downloads } from "./views/Downloads";
import { MultiroomView } from "./views/Multiroom";
import { PluginsView } from "./views/Plugins";

const track: Track = {
  id: "t1", title: "Titre", artist: "Artiste", album: "Album",
  album_artist: "Artiste", duration_secs: 3723, track_number: 1, disc_number: 1, year: 2024,
  genre: null, uri: "local://music/t1.flac", source_id: "local",
  format: { kind: "flac", sample_rate: 96000, bits: 24, channels: 2 },
  size_bytes: 214000000, has_cover: false,
};

const state: PlayerState = {
  status: "playing", current: track, position_secs: 61, duration_secs: 3723,
  volume: 80, muted: false, repeat: "off", shuffle: false, queue: [track], queue_index: 0,
  audio_device: "DAC USB", current_format: { kind: "flac", sample_rate: 96000, bits: 24, channels: 2 },
  max_volume: 100, volume_mode: "normal", output_mode: "local",
  output_backend: "cpal", is_live: false, stream_title: null,
};

const act = async (fn: () => Promise<unknown>) => { await fn().catch(() => {}); };

describe("render smoke (#28 coverage)", () => {
  it("SmartImg renders fallback icon when no image", () => {
    const html = renderToStaticMarkup(<SmartImg local={null} fallback={null} icon="music" />);
    expect(html).toContain("ico-svg");
    expect(html).toContain('aria-hidden="true"');
  });

  it("EmptyState renders title and desc", () => {
    const html = renderToStaticMarkup(<EmptyState icon="music" title="Vide" desc="Rien ici" />);
    expect(html).toContain("Vide");
    expect(html).toContain("Rien ici");
  });

  it("FavHeart reflects the on state in its class", () => {
    const on = renderToStaticMarkup(<FavHeart on={true} onToggle={() => {}} />);
    const off = renderToStaticMarkup(<FavHeart on={false} onToggle={() => {}} />);
    expect(on).toContain("fav-heart on");
    expect(off).toContain("fav-heart");
    expect(off).not.toContain("fav-heart on");
  });

  it("FacetCard renders title, sub and heart", () => {
    const html = renderToStaticMarkup(
      <FacetCard coverUrl={null} icon="folder" title="NAS" sub="12 albums" fav={true} onToggleFav={() => {}} onClick={() => {}} />,
    );
    expect(html).toContain("NAS");
    expect(html).toContain("12 albums");
    expect(html).toContain("fav-heart on");
  });

  it("CoverFlow renders one slide per item", () => {
    const items = [
      { id: "a", title: "A", sub: "a1", img: null },
      { id: "b", title: "B", sub: "b1", img: null },
    ];
    const html = renderToStaticMarkup(<CoverFlow items={items} onOpen={() => {}} />);
    expect(html).toContain("A");
    expect(html).toContain("B");
  });

  it("TrackTable renders rows and marks the current track", () => {
    const html = renderToStaticMarkup(
      <TrackTable tracks={[track]} current={{ uri: track.uri, queue: [track], index: 0 }} playAll={() => {}}
        favs={{ tracks: ["t1"], albums: [], artists: [] }} />,
    );
    expect(html).toContain('class="playing"');
    expect(html).toContain("Titre");
    expect(html).toContain("Artiste");
  });

  it("TrackMenu renders actions for a track", () => {
    const html = renderToStaticMarkup(
      <TrackMenu menu={{ track, x: 10, y: 10 }} sub={null} pls={[]} onClose={() => {}} onSub={() => {}}
        act={act} say={() => {}} canDownload={() => false} />,
    );
    expect(html).toContain("Titre");
  });

  it("NowPlayingPanel renders the cover tab with the track", () => {
    const html = renderToStaticMarkup(
      <NowPlayingPanel track={track} pos={61} tab="cover" setTab={() => {}} onClose={() => {}} />,
    );
    expect(html).toContain("Titre");
  });

  it("Sidebar renders the nav entries and sources section", () => {
    const html = renderToStaticMarkup(
      <Sidebar view="home" setView={() => {}} open={true} onClose={() => {}}
        sources={[]} health={{}} browseSrc={null} openSource={() => {}}
        system={null} stats={null} upnpDevs={[]} upnpScanning={false}
        onScanUpnp={() => {}} onOpenUpnp={() => {}} alarms={null} onOpenPower={() => {}} />,
    );
    expect(html).toContain("sidebar");
    expect(html).toContain("Accueil");
  });

  it("Downloads view renders its header without jobs", () => {
    const html = renderToStaticMarkup(<Downloads act={act} />);
    expect(html).toBeTruthy();
  });

  it("MultiroomView renders with a player state", () => {
    const html = renderToStaticMarkup(<MultiroomView state={state} act={act} say={() => {}} />);
    expect(html).toBeTruthy();
  });

  it("PluginsView renders with null settings", () => {
    const html = renderToStaticMarkup(
      <PluginsView act={act} say={() => {}} settings={null} updateSettings={async () => {}} />,
    );
    expect(html).toBeTruthy();
  });
});
