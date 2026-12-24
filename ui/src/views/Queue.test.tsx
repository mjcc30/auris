// Queue (#432) : drag-handle, boutons ↑ ↓ × avec aria-label, piste courante
// surlignée. Rendu via react-dom/server (markup statique).

import { renderToStaticMarkup } from "react-dom/server";

import { describe, expect, it } from "vitest";

import type { PlayerState, Track } from "../api";

import { Queue } from "./Queue";

const track = (n: number): Track => ({
  id: `t${n}`,
  title: `Morceau ${n}`,
  artist: "Artiste Test",
  album: "Album Test",
  album_artist: "Artiste Test",
  duration_secs: 200 + n,
  track_number: n,
  disc_number: 1,
  year: 2026,
  genre: null,
  uri: `auris://local/t${n}`,
  source_id: "local",
  format: null,
  size_bytes: null,
  has_cover: false,
});

function state(): PlayerState {
  return {
    status: "playing",
    current: track(1),
    position_secs: 3,
    duration_secs: 201,
    volume: 80,
    muted: false,
    repeat: "off",
    shuffle: false,
    queue: [track(1), track(2), track(3)],
    queue_index: 1,
    audio_device: null,
    current_format: null,
    max_volume: 100,
    volume_mode: "percent",
    output_mode: "local",
    output_backend: "cpal",
    is_live: false,
    stream_title: null,
  } as PlayerState;
}

function renderQueue(): string {
  // apostrophes échappées en &#x27; par react-dom/server : on décode.
  return renderToStaticMarkup(
    <Queue state={state()} act={async (fn) => { await fn().catch(() => {}); }} say={() => {}} onStopFlow={() => {}}
      playAll={() => {}} autoMix={false} onToggleAutoMix={() => {}} />
  ).replace(/&#x27;/g, "'");
}

describe("Queue (#432 réordonnancement façon Nova)", () => {
  it("chaque ligne a un drag-handle avec aria-label", () => {
    const html = renderQueue();
    expect((html.match(/class="grip"/g) || []).length).toBe(3);
    expect((html.match(/aria-label="Déplacer dans la file d'attente"/g) || []).length).toBe(3);
    expect((html.match(/draggable="true"/g) || html.match(/draggable=""/g) || []).length).toBe(3);
  });

  it("boutons ↑ ↓ × avec aria-label, désactivés aux bords", () => {
    const html = renderQueue();
    expect((html.match(/aria-label="Monter dans la file d'attente"/g) || []).length).toBe(3);
    expect((html.match(/aria-label="Descendre dans la file d'attente"/g) || []).length).toBe(3);
    expect((html.match(/aria-label="Retirer de la file d'attente"/g) || []).length).toBe(3);
    // première ligne : « Monter » désactivé ; dernière : « Descendre » désactivé
    expect(html).toMatch(/aria-label="Monter dans la file d'attente"[^>]*disabled/);
    expect(html).toMatch(/aria-label="Descendre dans la file d'attente"[^>]*disabled/);
  });

  it("la piste courante a la classe « playing »", () => {
    const html = renderQueue();
    expect((html.match(/class="playing"/g) || []).length).toBe(1);
  });
});

describe("Queue drawn again only when its rows change (#1023)", () => {
  const props = (over: Partial<PlayerState>) => ({ state: { ...held, ...over }, autoMix: false }) as never;
  const held = state();
  const same = (Queue as unknown as { compare: (a: never, b: never) => boolean }).compare;

  it("not for the clock, the volume or a state with the same queue", () => {
    expect(same(props({}), props({ position_secs: 99, volume: 3 }))).toBe(true);
  });

  it.each<Partial<PlayerState>>([{ queue: [track(2)] }, { queue_index: 2 }, { status: "stopped" }, { is_live: true }])(
    "for %o", (change) => expect(same(props({}), props(change))).toBe(false));
});
