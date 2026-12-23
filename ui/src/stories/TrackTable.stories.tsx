import type { Meta, StoryObj } from "@storybook/react";
import { expect, fn, userEvent, waitFor, within } from "storybook/test";
import type { Favorites, Track } from "../api";
import { TrackTable } from "../components/TrackTable";

const tracks: Track[] = [
  { id: "t1", title: "AFT 1211 SG WRITERS FEST #1", artist: "938NOW", album: "Writers Fest", album_artist: "938NOW", duration_secs: 3723, track_number: 1, disc_number: 1, year: 2024, genre: null, uri: "local://music/938now/t1.flac", source_id: "local", format: { kind: "flac", sample_rate: 96000, bits: 24, channels: 2 }, size_bytes: 214000000, has_cover: false },
  { id: "t2", title: "Ride The Lightning", artist: "Metallica", album: "Ride The Lightning", album_artist: "Metallica", duration_secs: 413, track_number: 1, disc_number: 1, year: 1984, genre: "Metal", uri: "local://music/metallica/rtl.flac", source_id: "local", format: { kind: "flac", sample_rate: 44100, bits: 16, channels: 2 }, size_bytes: 30000000, has_cover: false, ai_flag: true },
  { id: "t3", title: "So What", artist: "Miles Davis", album: "Kind of Blue", album_artist: "Miles Davis", duration_secs: 545, track_number: 1, disc_number: 1, year: 1959, genre: "Jazz", uri: "local://music/miles/kob.flac", source_id: "local", format: null, size_bytes: 0, has_cover: false },
];

const favs: Favorites = { tracks: ["t1"], albums: [], artists: [] };

const meta = {
  title: "1. Composants/TrackTable",
  component: TrackTable,
  parameters: { layout: "fullscreen" },
  args: {
    tracks,
    current: { uri: "local://music/metallica/rtl.flac", queue: [], index: null },
    playAll: fn(),
  },
} satisfies Meta<typeof TrackTable>;
export default meta;
type Story = StoryObj<typeof meta>;

export const Liste: Story = {};

export const Chargement: Story = { args: { loading: true, tracks: [] } };

export const Vide: Story = { args: { tracks: [] } };

export const AvecFavorisEtReordonnancement: Story = {
  args: { favs, onToggleFav: fn(), onMove: fn(), albumCover: "/icon-192.png" },
};

/** Interaction test: clicking a row plays from that track on (playAll with the slice).
 *  #832: the single-click action is deferred to arbitrate against a double-click. */
export const ClicLigne: Story = {
  play: async ({ canvasElement, args }) => {
    const canvas = within(canvasElement);
    const rows = canvas.getAllByRole("row");
    // header + 3 tracks
    await expect(rows).toHaveLength(4);
    await userEvent.click(within(rows[3]).getByText("So What"));
    await waitFor(() => expect(args.playAll).toHaveBeenCalledWith([tracks[2]]));
  },
};

/** Interaction test (#832): a double-click adds the track to the queue (window
 *  event « auris:queue-add ») and never triggers the single-click playAll. */
export const DoubleClicLigne: Story = {
  play: async ({ canvasElement, args }) => {
    const canvas = within(canvasElement);
    const rows = canvas.getAllByRole("row");
    const events: string[] = [];
    window.addEventListener("auris:queue-add", () => events.push("add"));
    await userEvent.dblClick(within(rows[1]).getByText("AFT 1211 SG WRITERS FEST #1"));
    // au-delà du délai d'arbitrage, le simple clic ne doit pas avoir tiré
    await new Promise((r) => setTimeout(r, 400));
    await expect(args.playAll).not.toHaveBeenCalled();
    await expect(events).toEqual(["add"]);
  },
};

/** Interaction test: the fav heart toggles without triggering the row click. */
export const FavoriLigne: Story = {
  args: { favs, onToggleFav: fn(), playAll: fn() },
  play: async ({ canvasElement, args }) => {
    const canvas = within(canvasElement);
    const heart = canvas.getAllByRole("button", { name: /favoris/i })[0];
    await userEvent.click(heart);
    await expect(args.onToggleFav).toHaveBeenCalledWith("track", "t1");
    await expect(args.playAll).not.toHaveBeenCalled();
  },
};
