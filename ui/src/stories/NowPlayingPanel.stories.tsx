import { useState } from "react";
import type { Meta, StoryObj } from "@storybook/react";
import { expect, fn, userEvent, waitFor, within } from "storybook/test";
import { api, type InfosResponse, type LyricsResponse, type Track } from "../api";
import { NowPlayingPanel } from "../components/NowPlayingPanel";
import type { NpTab } from "../views/types";

// Stub the backend: the static Storybook build has no /api/lyrics or /api/infos.
api.lyrics = async (): Promise<LyricsResponse> => ({
  track_id: "t1",
  source: "lrclib",
  plain: null,
  synced: [
    [0, "So what if you're a dreamer"],
    [12.5, "…and you're a thinker"],
    [25, "Ride the lightning, Metallica"],
    [61, "(ligne active à pos=61)"],
  ],
});
api.infos = async (): Promise<InfosResponse> => ({
  track_id: "t1",
  title: "Ride The Lightning",
  artist: "Metallica",
  album: "Ride The Lightning",
  album_artist: "Metallica",
  track_number: 1,
  disc_number: 1,
  year: 1984,
  genre: "Metal",
  duration_secs: 413,
  format: { kind: "flac", sample_rate: 96000, bits: 24, channels: 2 },
  bpm: 120,
  composer: "Hetfield, Ulrich",
  producer: null,
  label: "Megaforce",
  publisher: null,
  isrc: null,
  copyright: null,
  comment: null,
  bio: "Metallica est un groupe de thrash metal américain formé en 1981.",
  album_info: { title: "Ride The Lightning", artist: "Metallica", year: 1984, track_count: 8, duration_secs: 3723, label: "Megaforce", copyright: null },
  musicbrainz: null,
} as InfosResponse);

const track: Track = {
  id: "t2", title: "Ride The Lightning", artist: "Metallica", album: "Ride The Lightning",
  album_artist: "Metallica", duration_secs: 413, track_number: 1, disc_number: 1, year: 1984,
  genre: "Metal", uri: "local://music/metallica/rtl.flac", source_id: "local",
  format: { kind: "flac", sample_rate: 96000, bits: 24, channels: 2 },
  size_bytes: 30000000, has_cover: true,
};

function StatefulPanel({ initialTab, live }: { initialTab: NpTab; live?: boolean }) {
  const [tab, setTab] = useState<NpTab>(initialTab);
  return (
    <NowPlayingPanel
      track={track}
      pos={61}
      tab={tab}
      setTab={setTab}
      onClose={fn()}
      isLive={live}
      streamTitle={live ? "Metallica — Ride The Lightning (live FIP)" : null}
      karaoke={false}
      onKaraoke={fn()}
      quickActions={["share", "karaoke"]}
      onQuickAction={fn()}
    />
  );
}

const meta = {
  title: "1. Composants/NowPlayingPanel",
  component: StatefulPanel,
  parameters: { layout: "fullscreen" },
  args: { initialTab: "cover" as NpTab },
} satisfies Meta<typeof StatefulPanel>;
export default meta;
type Story = StoryObj<typeof meta>;

export const Pochette: Story = {};

export const Infos: Story = { args: { initialTab: "infos" } };

export const Paroles: Story = { args: { initialTab: "lyrics" } };

export const RadioLive: Story = {
  args: { initialTab: "cover", live: true },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await expect(canvas.getByText("EN DIRECT")).toBeInTheDocument();
    // A live stream has no lyrics tab
    await expect(canvas.queryByRole("button", { name: "Paroles" })).toBeNull();
  },
};

/** Interaction test: switching tabs via the tab bar. */
export const ChangeOnglet: Story = {
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await userEvent.click(canvas.getByRole("button", { name: "Paroles" }));
    await waitFor(() => expect(canvas.getByText("Ride the lightning, Metallica")).toBeInTheDocument());
  },
};

/** Interaction test: double-click on the cover opens the zen fullscreen view (#214). */
export const ZenPleinEcran: Story = {
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    const cover = canvas.getByRole("button", { name: "Agrandir la pochette (double-clic)" });
    await userEvent.dblClick(cover);
    await waitFor(() => expect(canvas.getByRole("dialog")).toBeInTheDocument());
    // Escape closes it
    await userEvent.keyboard("{Escape}");
    await waitFor(() => expect(canvas.queryByRole("dialog")).toBeNull());
  },
};
