import type { Meta, StoryObj } from "@storybook/react";
import { fn } from "storybook/test";
import type { PlayerState, Track } from "../api";
import { PlayerBar } from "../components/PlayerBar";

const track: Track = {
  id: "t1", title: "AFT 1211 SG WRITERS FEST #1", artist: "938NOW", album: "Writers Fest",
  album_artist: "938NOW", duration_secs: 3723, track_number: 1, disc_number: 1, year: 2024,
  genre: null, uri: "local://music/938now/t1.flac", source_id: "local",
  format: { kind: "flac", sample_rate: 96000, bits: 24, channels: 2 },
  size_bytes: 214000000, has_cover: false,
};

const base: PlayerState = {
  status: "playing", current: track, position_secs: 61, duration_secs: 3723,
  volume: 80, muted: false, repeat: "off", shuffle: false, queue: [track], queue_index: 0,
  audio_device: "DAC USB", current_format: { kind: "flac", sample_rate: 96000, bits: 24, channels: 2 },
  max_volume: 100, volume_mode: "normal", output_mode: "local",
  output_backend: "exclusif 96000 Hz, 24 bits PCM, 2 ch", is_live: false, stream_title: null,
};

const liveTrack: Track = { ...track, id: "r1", title: "FIP", uri: "http://stream.radio.fr/fip.mp3", format: null, duration_secs: null };
// #1209: a live radio stream is lossy, so storybook runs the lossy fmtFormat path.
const live: PlayerState = { ...base, current: liveTrack, is_live: true, stream_title: "Artiste — Titre en cours", position_secs: 1234, duration_secs: 0, current_format: { kind: "pcm", codec: "aac", bits: 16, sample_rate: 44100, channels: 2 } };

const props = {
  devices: [{ name: "DAC USB", is_default: true, sample_rates: [44100, 96000, 192000], supports_i24: true, supports_f32: true, max_channels: 2 }],
  act: async (f: () => Promise<unknown>) => { await f().catch(() => {}); },
  say: fn(),
  alarms: null,
  refreshDevices: async () => {},
  npOpen: false,
  onToggleNp: fn(),
  onToggleDisplay: fn(),
  onOpenSignalPath: fn(),
};

const meta = {
  title: "1. Composants/PlayerBar",
  component: PlayerBar,
  parameters: { layout: "fullscreen" },
  decorators: [(Story: React.ComponentType) => <div style={{ minHeight: "100vh", display: "flex", flexDirection: "column", justifyContent: "flex-end" }}><Story /></div>],
} satisfies Meta<typeof PlayerBar>;
export default meta;
type Story = StoryObj<typeof meta>;

export const LectureHires: Story = { args: { ...props, state: base } };
export const Pause: Story = { args: { ...props, state: { ...base, status: "paused" } } };
export const RadioLive: Story = { args: { ...props, state: live } };
export const Vide: Story = { args: { ...props, state: null } };
// #28 : menu « Lire sur… » déplié avec la liste Cast, et état « cast actif »
export const MenuLireSurCast: Story = { args: { ...props, state: base, initialMenuOpen: true, initialCastOpen: true } };
export const CastActif: Story = { args: { ...props, state: { ...base, output_mode: "cast", audio_device: "cast:Salle TV" }, initialMenuOpen: true, initialCastOpen: true } };
