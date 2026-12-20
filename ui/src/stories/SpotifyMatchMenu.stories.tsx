import type { Meta, StoryObj } from "@storybook/react";
import { expect, fn, userEvent, waitFor, within } from "storybook/test";
import { api, type MatchCandidate, type Track } from "../api";
import { SpotifyMatchMenu } from "../components/SpotifyMatchMenu";

// #832 : menu « Choisir une autre vidéo » d'un titre Spotify de la file.
// Stub the backend: the static Storybook build has no /api/spotify/*.
const CANDIDATES: MatchCandidate[] = [
  { source_id: "yt", source_name: "YouTube", uri: "src://yt/video/dQw4w9WgXcQ", title: "Rick Astley - Never Gonna Give You Up (Official Video)", duration_secs: 213, duration_gap_secs: 0, accepted: true, chosen: false },
  { source_id: "yt", source_name: "YouTube", uri: "src://yt/video/live1988", title: "Rick Astley - Never Gonna Give You Up (Live 1988)", duration_secs: 230, duration_gap_secs: 17, accepted: false, chosen: false },
];
const matchCalls: Array<{ uri: string; chosen: string }> = [];
const forgetCalls: string[] = [];
api.spotifyCandidates = async () => CANDIDATES;
api.spotifyMatch = async (uri: string, chosen: string) => {
  matchCalls.push({ uri, chosen });
  return { uri, chosen };
};
api.spotifyForgetMatch = async (uri: string) => {
  forgetCalls.push(uri);
  return { removed: true };
};

const track: Track = {
  id: "sp1", title: "Never Gonna Give You Up", artist: "Rick Astley", album: "Whenever You Need Somebody",
  album_artist: "Rick Astley", duration_secs: 213, track_number: 1, disc_number: 1, year: 1987, genre: null,
  uri: "spotify:track:4cOdK2wGLETKBW3PvgPWqT", source_id: "spotify", format: null, size_bytes: null, has_cover: false,
};

const meta = {
  title: "1. Composants/SpotifyMatchMenu",
  component: SpotifyMatchMenu,
  parameters: { layout: "fullscreen" },
  args: { track, x: 40, y: 40, onClose: fn(), act: async (f: () => Promise<unknown>) => { await f(); } },
} satisfies Meta<typeof SpotifyMatchMenu>;
export default meta;
type Story = StoryObj<typeof meta>;

/** Les copies candidates : source, titre, durée, écart de durée. */
export const Copies: Story = {
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await waitFor(() => expect(canvas.getByText(/Official Video/)).toBeInTheDocument());
    await expect(canvas.getByText(/\+17 s/)).toBeInTheDocument();
    // pas d'option « Oublier » tant qu'aucun choix n'est mémorisé
    expect(canvas.queryByText(/Oublier ce choix/)).not.toBeInTheDocument();
  },
};

/** Interaction test : choisir une copie la mémorise via PUT /api/spotify/match. */
export const ChoisirUneCopie: Story = {
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    const item = await canvas.findByText(/Live 1988/);
    await userEvent.click(item);
    await waitFor(() => expect(matchCalls).toEqual([{ uri: track.uri, chosen: "src://yt/video/live1988" }]));
  },
};

/** Une copie déjà choisie : badge « choisie » + option « Oublier ce choix » (DELETE). */
export const ChoixMemorise: Story = {
  // The stub must be in place before the component mounts and fetches the
  // candidates: a play() function runs after the first render (too late).
  beforeEach: () => {
    const previous = api.spotifyCandidates;
    api.spotifyCandidates = async () => CANDIDATES.map((c) => ({ ...c, chosen: c.uri === "src://yt/video/live1988" }));
    return () => {
      api.spotifyCandidates = previous;
    };
  },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await waitFor(() => expect(canvas.getByText(/choisie/i)).toBeInTheDocument());
    const forget = canvas.getByText(/Oublier ce choix/);
    await userEvent.click(forget);
    await waitFor(() => expect(forgetCalls).toEqual([track.uri]));
  },
};
