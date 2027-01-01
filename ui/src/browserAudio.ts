// « Jouer ici » : lecteur WebAudio qui consomme le flux PCM binaire de /ws/audio.
import { isDemo } from "./demo";
import { withDevice } from "./device";
// Frames: JSON text {"type":"audio_spec"|"audio_flush"|"audio_mode"|"audio_lag"}, binary = interleaved f32 LE.

// Scheduling of the next audio buffer (#321): a jank of the main thread
// (e.g. mounting the zen overlay) delays WebSocket delivery; resyncing with a
// 120 ms lookahead then punches a 120 ms hole in the sound. Keep the gap as
// small as possible (minLead). Pure — unit-tested in browserAudio.test.ts.
// null (#1061): enough sound is planned already, do not play this buffer.
// Starting it earlier would play two moments of the track at once, keeping it
// would make Pause and Next late by the whole length of a network cut.
export function nextStartTime(
  next: number,
  now: number,
  minLead = 0.05,
  maxLead = 0.5,
): number | null {
  if (next < now + minLead) return now + minLead;
  return next > now + maxLead ? null : next;
}

/** Longest reserve, in seconds. */
const MAX_LEAD = 0.5;
/**
 * The same once the network stopped (#1061): the late sound is played after the sound already
 * planned, so nothing is lost and it becomes the reserve for the next cut.
 */
const MAX_LEAD_AFTER_CUT = 2.5;
/** A delay above MAX_LEAD that no piece needed for this long is given back (#1061), in seconds. */
const CALM_SECS = 30;
/** Speed that gives it back: 0.3 s less delay per minute, 9 cents higher. */
const CATCH_UP = 1.005;

export class BrowserAudio {
  private ws: WebSocket | null = null;
  private ctx: AudioContext | null = null;
  private planned = new Set<AudioBufferSourceNode>();
  private nextTime = 0; // 0: nothing planned, the next piece starts a track or follows a pause
  private maxLead = MAX_LEAD;
  // Smallest reserve seen by a piece on arrival: in this calm period, in the one before.
  private low = Infinity;
  private lastLow = 0;
  private lowSince = 0;
  private rate = 44100;
  private channels = 2;
  private running = false;
  private heard = 0; // when the socket last brought something

  get active(): boolean {
    return this.running;
  }

  // #536 (iOS Safari): an AudioContext created outside a user gesture stays
  // "suspended" and resume() only succeeds inside a gesture. The WS-driven
  // start() below runs too late on iPad, so the /ws/audio stream stayed silent.
  // Call unlock() from a pointerdown/keydown handler (App.tsx) so the context
  // is already "running" when the first audio frames arrive.
  unlock(): void {
    if (isDemo()) return;
    const ctx = this.ensureCtx();
    if (ctx.state !== "running") void ctx.resume();
  }

  start(): void {
    // #480 : preview démo sans backend -> pas de flux /ws/audio.
    if (this.ws || isDemo()) return;
    this.running = true;
    const proto = location.protocol === "https:" ? "wss" : "ws";
    // the server only streams to the targeted device (#668)
    const ws = new WebSocket(withDevice(`${proto}://${location.host}/ws/audio`));
    ws.binaryType = "arraybuffer";
    ws.onmessage = (e) => {
      this.heard = Date.now();
      this.onMessage(e);
    };
    // a socket closed late must not forget the one that took its place
    ws.onclose = ws.onerror = () => {
      if (this.ws === ws) this.ws = null;
    };
    this.ws = ws;
  }

  /**
   * #1131, after the server was away: opens the socket again, and replaces one that
   * brings nothing any more. The context and the sound planned stay: no new gesture.
   */
  reconnect(): void {
    if (!this.running || (this.ws && Date.now() - this.heard < 1000)) return;
    this.ws?.close();
    this.ws = null;
    this.start();
  }

  stop(): void {
    this.running = false;
    try {
      this.ws?.close();
    } catch { /* déjà fermé */ }
    this.ws = null;
    if (this.ctx) {
      void this.ctx.close().catch(() => {});
      this.ctx = null;
    }
    this.planned.clear();
    this.nextTime = 0;
    this.low = Infinity;
    this.lastLow = this.lowSince = 0; // the clock of the next context starts at 0
  }

  private ensureCtx(): AudioContext {
    if (!this.ctx) {
      const AC = window.AudioContext ?? (window as unknown as { webkitAudioContext: typeof AudioContext }).webkitAudioContext;
      this.ctx = new AC();
    }
    if (this.ctx.state === "suspended") void this.ctx.resume();
    return this.ctx;
  }

  private onMessage(e: MessageEvent): void {
    if (typeof e.data === "string") {
      try {
        const m = JSON.parse(e.data) as { type?: string; sample_rate?: number; channels?: number };
        if (m.type === "audio_spec") {
          this.rate = m.sample_rate ?? 44100;
          this.channels = m.channels ?? 2;
          this.newStream();
        }
        if (m.type === "audio_flush") this.dropPlanned();
        // audio_mode / audio_lag : informatifs, rien à faire
      } catch { /* trame ignorée */ }
      return;
    }
    const samples = new Float32Array(e.data as ArrayBuffer);
    if (samples.length > 0) this.play(samples);
  }

  /** New track or format: it follows the sound still planned (#1061), a command sent audio_flush before. */
  private newStream(): void {
    const left = this.nextTime - (this.ctx?.currentTime ?? 0);
    if (left <= 0) this.nextTime = 0; // the track took time to open: not a network cut
    // its first pieces may come at once: room for them after that end
    else this.maxLead = Math.max(this.maxLead, Math.min(left + MAX_LEAD, MAX_LEAD_AFTER_CUT));
  }

  private play(samples: Float32Array): void {
    if (!this.running) return;
    const ctx = this.ensureCtx();
    // Clock stopped (waiting for the gesture): sound kept now would be heard late (#1061).
    if (ctx.state !== "running") return;
    const frames = Math.floor(samples.length / this.channels);
    if (frames === 0) return;
    const now = ctx.currentTime;
    // the sound ran out: a start or a pause (nothing planned), else the network
    if (this.nextTime < now) this.maxLead = this.nextTime === 0 ? MAX_LEAD : MAX_LEAD_AFTER_CUT;
    const at = nextStartTime(this.nextTime, now, undefined, this.maxLead);
    if (at === null) return;
    const buf = ctx.createBuffer(this.channels, frames, this.rate);
    for (let ch = 0; ch < this.channels; ch++) {
      const d = buf.getChannelData(ch);
      for (let i = 0; i < frames; i++) d[i] = samples[i * this.channels + ch];
    }
    const src = ctx.createBufferSource();
    src.buffer = buf;
    src.connect(ctx.destination);
    const speed = this.speed(at - now, now);
    src.playbackRate.value = speed;
    src.onended = () => this.planned.delete(src);
    this.planned.add(src);
    src.start(at);
    this.nextTime = at + buf.duration / speed;
  }

  private speed(lead: number, now: number): number {
    if (now - this.lowSince > CALM_SECS) {
      this.lastLow = this.low;
      this.low = Infinity;
      this.lowSince = now;
    }
    this.low = Math.min(this.low, lead);
    return Math.min(this.low, this.lastLow) > MAX_LEAD ? CATCH_UP : 1;
  }

  /** Silences the sound planned and not heard yet; the next piece starts at once. */
  private dropPlanned(): void {
    for (const src of this.planned) src.stop();
    this.planned.clear();
    this.nextTime = 0;
  }
}
