import type { PlayerState } from "./apiPlayer";

/** Without an answer after this long, the server's value wins over the optimistic one. */
export const OPTIMISTIC_MAX_MS = 5000;

interface Optimistic {
  patch: Partial<PlayerState>;
  sentAt: number;
  /** Tick at which the server accepted the command, null until then. */
  answered: number | null;
}

/**
 * Single owner of the player state shown by the UI (#923): the last server
 * state, plus the optimistic values of the commands it may not include yet.
 * A command is confirmed by the first state read that starts after its answer.
 */
export class PlayerSync {
  /** Always up to date, even before React renders again. */
  current: PlayerState | null = null;
  private server: PlayerState | null = null;
  private pending: Optimistic[] = [];
  /** Orders reads, answers and events as the browser saw them. */
  private tick = 0;
  private lastRead = 0;
  private lastEvent = 0;

  constructor(private onChange: (s: PlayerState | null) => void, private now: () => number = Date.now) {}

  /** State pushed by the WebSocket: its age relative to a pending command is unknown. */
  onEvent(s: PlayerState) {
    this.lastEvent = ++this.tick;
    this.server = s;
    this.publish();
  }

  /** Call right before requesting the state, then call the result with the response. */
  startRead(): (s: PlayerState) => void {
    const started = ++this.tick;
    return (s) => {
      if (started < this.lastRead) return;
      this.lastRead = started;
      this.pending = this.pending.filter((p) => p.answered === null || p.answered > started);
      // The server pushes every change: an event received meanwhile is at least as new.
      if (started > this.lastEvent) this.server = s;
      this.publish();
    };
  }

  /** Shows `patch` at once; call the result with whether the server accepted the command. */
  optimistic(patch: Partial<PlayerState>): (ok: boolean) => void {
    const entry: Optimistic = { patch, sentAt: this.now(), answered: null };
    this.pending.push(entry);
    this.publish();
    return (ok) => {
      entry.answered = ++this.tick;
      if (ok) return;
      this.pending = this.pending.filter((p) => p !== entry);
      this.publish();
    };
  }

  private publish() {
    const now = this.now();
    this.pending = this.pending.filter((p) => now - p.sentAt < OPTIMISTIC_MAX_MS);
    this.current = this.server && this.pending.reduce((s, p) => ({ ...s, ...p.patch }), this.server);
    this.onChange(this.current);
  }
}
