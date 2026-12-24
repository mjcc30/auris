// « Jouer ici » : lecteur WebAudio qui consomme le flux PCM binaire de /ws/audio.
import { isDemo } from "./demo";
import { withDevice } from "./device";
// Trames : texte JSON {"type":"audio_spec"|"audio_mode"|"audio_lag"}, binaire = f32 LE entrelacés.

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
/** A position this far ahead of where playback would be is a seek (#1061), in seconds. */
const SEEK_JUMP = 2;
/** This close to its duration, a track that stops has ended by itself (#1061), in seconds. */
const END_SECS = 1.5;

export class BrowserAudio {
  private ws: WebSocket | null = null;
  private ctx: AudioContext | null = null;
  private planned = new Set<AudioBufferSourceNode>();
  private nextTime = 0; // 0: nothing planned, the next piece starts a track or follows a pause
  private maxLead = MAX_LEAD;
  private watch: ReturnType<typeof setInterval> | undefined;
  private wasPlaying = false;
  private unwatchSeek = () => {};
  private last = { track: "", position: 0, duration: 0, at: 0 }; // last position given by App.tsx
  private tail = 0; // nextTime when the page learned that a track ended by itself
  // Smallest reserve seen by a piece on arrival: in this calm period, in the one before.
  private low = Infinity;
  private lastLow = 0;
  private lowSince = 0;
  private rate = 44100;
  private channels = 2;
  private running = false;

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
    ws.onmessage = (e) => this.onMessage(e);
    ws.onclose = () => {
      this.ws = null;
    };
    ws.onerror = () => {
      this.ws = null;
    };
    this.ws = ws;
    this.watch = setInterval(() => this.checkPlaying(), 100);
    this.watchSeek();
  }

  // Pause and Stop send nothing on /ws/audio, so they look like a network cut:
  // App.tsx gives the player status to the browser, read it there (#1061).
  private checkPlaying(): void {
    const status = navigator.mediaSession?.playbackState;
    const playing = status === "playing";
    // end of the queue: the last sound planned is still to be heard
    const ended = status === "none" && this.ending();
    if (this.wasPlaying && !playing && !ended) this.dropPlanned();
    this.wasPlaying = playing;
  }

  /**
   * The server is ahead of the sound: when a track ends by itself, its end is still planned here.
   * Past the longest reserve nothing of it is left, and the last position may be an older track's
   * (a radio gives none).
   */
  private ending(): boolean {
    const { position, duration, at } = this.last;
    const left = duration - position - (performance.now() / 1000 - at);
    return duration > 0 && left < END_SECS && left > -MAX_LEAD_AFTER_CUT;
  }

  // A seek sends nothing on /ws/audio either. App.tsx writes each new position into the media
  // session, which has no getter: read it on the way in (#1061).
  private watchSeek(): void {
    const session = navigator.mediaSession;
    const write = session?.setPositionState;
    if (!write) return;
    session.setPositionState = (state) => {
      write.call(session, state);
      const { last } = this;
      const duration = state?.duration ?? 0;
      const track = `${session.metadata?.title}\n${session.metadata?.album}\n${duration}`;
      const position = state?.position ?? 0;
      const at = performance.now() / 1000;
      const moved = position - last.position;
      const same = track === last.track;
      // another track, or the same one repeated: the end of the previous one is still to be heard
      if (this.ending() && (!same || (moved < -1 && position < END_SECS))) this.tail = this.nextTime;
      // states held by the network arrive together: behind the clock, never back
      else if (same && (moved < -1 || moved > at - last.at + SEEK_JUMP)) this.dropPlanned();
      this.last = { track, position, duration, at };
    };
    this.unwatchSeek = () => { session.setPositionState = write; };
  }

  stop(): void {
    this.running = false;
    this.unwatchSeek();
    clearInterval(this.watch);
    this.wasPlaying = false;
    try {
      this.ws?.close();
    } catch { /* déjà fermé */ }
    this.ws = null;
    if (this.ctx) {
      void this.ctx.close().catch(() => {});
      this.ctx = null;
    }
    this.planned.clear();
    this.nextTime = this.tail = 0;
    this.last.duration = 0; // no position known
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
        // audio_mode / audio_lag : informatifs, rien à faire
      } catch { /* trame ignorée */ }
      return;
    }
    const samples = new Float32Array(e.data as ArrayBuffer);
    if (samples.length > 0) this.play(samples);
  }

  /** New track or format: it follows the end of a track that ended by itself, and replaces any other. */
  private newStream(): void {
    const left = this.nextTime - (this.ctx?.currentTime ?? 0);
    // the state that names the new track comes before or after this message
    const ended = this.nextTime === this.tail || this.ending();
    if (left <= 0 || !ended) return this.dropPlanned();
    // its first pieces come in a burst: room for them after that end
    this.maxLead = Math.max(this.maxLead, Math.min(left + MAX_LEAD, MAX_LEAD_AFTER_CUT));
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
