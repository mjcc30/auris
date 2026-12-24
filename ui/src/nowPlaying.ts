// Which row of a track list is the playing one (#903).
//
// Matched on the uri: radios, podcasts, Spotify results and files played from
// Browse get a fresh id from the server, and Browse entries have none.
import { type PlayerState, type Track } from "./api";

export type NowPlaying = { uri: string; queue: readonly Pick<Track, "uri">[]; index: number | null };

/** What the lists mark, playing or paused; nothing while stopped. */
export function nowPlaying(state: PlayerState | null): NowPlaying | null {
  if (!state?.current || state.status === "stopped") return null;
  return { uri: state.current.uri, queue: state.queue, index: state.queue_index };
}

/** The one row to mark in a list of uris, or -1. */
export function playingRow(uris: readonly string[], playing: NowPlaying | null | undefined): number {
  if (!playing) return -1;
  const first = uris.indexOf(playing.uri);
  if (first < 0 || uris.indexOf(playing.uri, first + 1) < 0) return first;
  // The same track twice: a click on a list queues its tail, which tells the
  // occurrence. Any other queue: the first one.
  const { queue, index } = playing;
  const start = uris.length - queue.length;
  if (index == null || start < 0 || uris[start + index] !== playing.uri) return first;
  return queue.every((tr, i) => tr.uri === uris[start + i]) ? start + index : first;
}

/** Class and aria-current of a row. */
export function playingProps(on: boolean, base = "") {
  return {
    className: [base, on ? "playing" : ""].filter(Boolean).join(" "),
    "aria-current": on ? ("true" as const) : undefined,
  };
}
