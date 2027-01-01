import type { PlayerState, ServerState, Track } from "./apiPlayer";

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
  private server: (PlayerState & Pick<ServerState, "queue_rev">) | null = null;
  /** Last queue received and its number: states come without it while it is the right one (#1023). */
  private queue: Track[] = [];
  private rev = 0;
  /** Queue an event named and never brought, already reported. */
  private missing = 0;
  private pending: Optimistic[] = [];
  /** Orders reads, answers and events as the browser saw them. */
  private tick = 0;
  private lastRead = 0;
  private lastEvent = 0;

  /** True while the server is away: an answer then is the copy of the service worker, maybe old (#1131). */
  away: () => boolean = () => false;

  constructor(private onChange: (s: PlayerState | null) => void, private now: () => number = Date.now) {}

  /** Number of the queue held, 0 for none: what a request says to get only another one. */
  get queueRev(): number {
    return this.rev;
  }

  /**
   * State pushed by the WebSocket: its age relative to a pending command is unknown.
   * False when the message that carried its queue was lost: read the state.
   */
  onEvent(s: ServerState): boolean {
    this.lastEvent = ++this.tick;
    this.server = this.whole(s);
    this.publish();
    if (s.queue || !s.queue_rev || s.queue_rev === this.rev || s.queue_rev === this.missing) return true;
    this.missing = s.queue_rev;
    return false;
  }

  /** Reads the state from the server, with the queue only if it is not the one held. */
  async read(get: (queueRev: number) => Promise<ServerState>): Promise<void> {
    const apply = this.startRead();
    apply(await get(this.rev));
  }

  /** Call right before requesting the state, then call the result with the response. */
  startRead(): (s: ServerState) => void {
    const started = ++this.tick;
    return (s) => {
      if (this.away() || started < this.lastRead) return;
      this.lastRead = started;
      this.pending = this.pending.filter((p) => p.answered === null || p.answered > started);
      // The server pushes every change: an event received meanwhile is at least as new.
      if (started > this.lastEvent) this.server = this.whole(s);
      // Newer, but without its queue when that message was lost.
      else if (s.queue && s.queue_rev && s.queue_rev === this.server?.queue_rev) this.server = { ...this.server, queue: this.whole(s).queue };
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

  private whole(s: ServerState): PlayerState & Pick<ServerState, "queue_rev"> {
    if (s.queue) { this.queue = s.queue; this.rev = s.queue_rev ?? 0; }
    return { ...s, queue: this.queue };
  }

  private publish() {
    const now = this.now();
    this.pending = this.pending.filter((p) => now - p.sentAt < OPTIMISTIC_MAX_MS);
    this.current = this.server && this.pending.reduce((s, p) => ({ ...s, ...p.patch }), this.server);
    this.onChange(this.current);
  }
}
