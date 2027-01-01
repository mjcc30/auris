// The /ws link with the server (#1131): opened again by itself after a cut, the
// "Connection lost" window only when the server stays away, the page reloaded only
// for another version of the server.

import { useEffect, useRef, useState } from "react";

import { api, type ServerState, type SystemInfo } from "./api";
import { takeRestartAsked } from "./apiHttp";
import { isDemo } from "./demo";
import { withDevice } from "./device";
import type { PlayerSync } from "./playerSync";

/** Without the server for this long, the window says it. */
export const LOST_AFTER_MS = 6000;
/** Wait before the first new socket, doubled after each failure up to RETRY_MAX_MS. */
export const RETRY_FIRST_MS = 500;
export const RETRY_MAX_MS = 2000;
/**
 * A socket still silent after this long is given up: the server sends the state at once.
 * That state holds the whole queue when it changed, slow to arrive on a slow link: each
 * socket that opened and is given up this way doubles the time, up to the limit, until
 * one answers. One that never opened was only connecting: the time stays.
 */
export const OPEN_TIMEOUT_MS = 5000;
export const OPEN_TIMEOUT_MAX_MS = 60_000;

interface LinkOptions {
  /** Asked for each new socket: it carries the queue held now. */
  url: () => string;
  onMessage: (data: string) => void;
  /** A new socket answered: what changed meanwhile has to be read. */
  onBack: () => void;
  onLost: (lost: boolean) => void;
}

/** One socket at a time, opened again until `stop`. */
export class ServerLink {
  private ws: WebSocket | null = null;
  private running = false;
  private hidden = false;
  private lost = false;
  private answered = false;
  private everAnswered = false;
  private everFailed = false;
  private opened = 0;
  private delay = RETRY_FIRST_MS;
  private giveUp = OPEN_TIMEOUT_MS;
  private retryTimer: ReturnType<typeof setTimeout> | undefined;
  private openTimer: ReturnType<typeof setTimeout> | undefined;
  private lostTimer: ReturnType<typeof setTimeout> | undefined;

  constructor(private opts: LinkOptions) {}

  /** The server went away and has not answered again: what the service worker answers is old. */
  get stale(): boolean {
    return this.everAnswered && !this.answered;
  }

  start(hidden = false): void {
    this.running = true;
    this.hidden = hidden;
    this.connect();
  }

  stop(): void {
    this.running = false;
    this.drop();
    this.stopCounting();
  }

  /** A new socket at once: the network is back, or the one held may be dead. */
  retry(): void {
    if (!this.running) return;
    this.delay = RETRY_FIRST_MS;
    this.drop();
    this.connect();
  }

  /** A locked screen freezes the sockets: the time without the server counts from the return. */
  setHidden(hidden: boolean): void {
    this.hidden = hidden;
    if (hidden) this.stopCounting();
    else this.retry();
  }

  private connect(): void {
    this.count();
    const again = this.opened++ > 0;
    let ws: WebSocket;
    try { ws = new WebSocket(this.opts.url()); }
    catch { this.failed(); return; }
    this.ws = ws;
    let open = false;
    const giveUp = () => {
      if (open) this.giveUp = Math.min(this.giveUp * 2, OPEN_TIMEOUT_MAX_MS);
      this.failed();
    };
    this.openTimer = setTimeout(giveUp, this.giveUp);
    ws.onopen = () => {
      open = true;
      // the page load: no server was lost, a long queue is only slow to arrive
      if (this.everFailed) return;
      this.stopCounting();
      clearTimeout(this.openTimer);
      this.openTimer = setTimeout(giveUp, OPEN_TIMEOUT_MAX_MS);
    };
    ws.onclose = () => this.failed();
    ws.onmessage = (e) => {
      // the first message, not `open`: a proxy can accept a socket without a server behind it
      const first = !this.answered;
      if (first) {
        this.answered = this.everAnswered = true;
        this.delay = RETRY_FIRST_MS;
        this.giveUp = OPEN_TIMEOUT_MS;
        clearTimeout(this.openTimer);
        this.stopCounting();
        this.setLost(false);
      }
      this.opts.onMessage(String(e.data));
      if (first && again) this.opts.onBack();
    };
  }

  private drop(): void {
    clearTimeout(this.retryTimer);
    clearTimeout(this.openTimer);
    const ws = this.ws;
    this.ws = null;
    this.answered = false;
    if (!ws) return;
    ws.onopen = ws.onmessage = ws.onclose = null;
    ws.close();
  }

  private failed(): void {
    this.everFailed = true;
    this.drop();
    if (takeRestartAsked()) this.setLost(true);
    else this.count();
    this.retryTimer = setTimeout(() => this.connect(), this.delay);
    this.delay = Math.min(this.delay * 2, RETRY_MAX_MS);
  }

  private count(): void {
    if (this.lostTimer !== undefined || this.lost || this.hidden) return;
    this.lostTimer = setTimeout(() => this.setLost(true), LOST_AFTER_MS);
  }

  private stopCounting(): void {
    clearTimeout(this.lostTimer);
    this.lostTimer = undefined;
  }

  private setLost(lost: boolean): void {
    if (lost === this.lost) return;
    this.lost = lost;
    if (lost) this.stopCounting();
    this.opts.onLost(lost);
  }
}

interface Reader {
  /** Applies a pushed state; false when its queue was lost. */
  state: (s: ServerState) => boolean;
  read: () => void;
  refresh: () => void;
  say: (msg: string, kind?: "error") => void;
}

/**
 * "state" events (position clock, every 500 ms) are applied without any request;
 * the others read everything again. Engine messages (stream error, output switch,
 * alarms…) are named by their level (#904): toast + refresh.
 */
export function readServerMessage(data: string, to: Reader): void {
  try {
    const ev = JSON.parse(data);
    if (ev?.type === "state" && ev.payload) { if (!to.state(ev.payload as ServerState)) to.read(); }
    else if (ev?.type && ev.payload?.message) { to.say(String(ev.payload.message), ev.type === "error" ? "error" : undefined); to.refresh(); }
    else if (ev?.type) to.refresh();
    else to.state(ev as ServerState);
  } catch { to.refresh(); }
}

/**
 * Keeps the page linked to the server and returns whether the window must show.
 * `onBack` runs after a new socket answered, the state being read again.
 */
export function useServerConnection({ player, refresh, say, onBack }: {
  player: PlayerSync;
  refresh: () => unknown;
  say: Reader["say"];
  onBack: () => void;
}): boolean {
  const [lost, setLost] = useState(false);
  useEffect(() => {
    // #480: the demo build has no server, so no socket.
    const link = isDemo() ? null : new ServerLink({
      url: () => withDevice(`${location.protocol === "https:" ? "wss" : "ws"}://${location.host}/ws`) + `&queue_rev=${player.queueRev}`,
      onMessage: (data) => readServerMessage(data, {
        state: (s) => player.onEvent(s),
        read: () => { player.read(api.state).catch(() => {}); },
        refresh,
        say,
      }),
      onBack: () => { refresh(); onBack(); },
      onLost: setLost,
    });
    if (link) player.away = () => link.stale;
    const onVisibility = () => link?.setHidden(document.visibilityState === "hidden");
    const onOnline = () => link?.retry();
    document.addEventListener("visibilitychange", onVisibility);
    window.addEventListener("online", onOnline);
    link?.start(document.visibilityState === "hidden");
    const poll = setInterval(refresh, 10000);
    return () => {
      clearInterval(poll);
      document.removeEventListener("visibilitychange", onVisibility);
      window.removeEventListener("online", onOnline);
      link?.stop();
    };
  }, [player, refresh, say, onBack]);
  return lost;
}

/** Another version of the server than the one this page started with: take its page. */
export function useReloadOnNewVersion(system: Pick<SystemInfo, "version" | "git"> | null): void {
  const known = useRef<string | null>(null);
  const version = system && `${system.version} ${system.git}`;
  useEffect(() => {
    if (!version) return;
    if (known.current && known.current !== version) location.reload();
    known.current = version;
  }, [version]);
}
