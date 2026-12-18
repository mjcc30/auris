// « Jouer ici » : lecteur WebAudio qui consomme le flux PCM binaire de /ws/audio.
import { isDemo } from "./demo";
import { withDevice } from "./device";
// Trames : texte JSON {"type":"audio_spec"|"audio_mode"|"audio_lag"}, binaire = f32 LE entrelacés.

// Scheduling of the next audio buffer (#321): a jank of the main thread
// (e.g. mounting the zen overlay) delays WebSocket delivery; resyncing with a
// 120 ms lookahead then punches a 120 ms hole in the sound. Keep the gap as
// small as possible (minLead), and clamp a too-old nextTime after a long stall
// (sleep, hidden tab) so playback resumes quickly instead of waiting for the
// stale schedule. Pure — unit-tested in browserAudio.test.ts.
export function nextStartTime(
  next: number,
  now: number,
  minLead = 0.05,
  maxLead = 0.5,
  lookahead = 0.12,
): number {
  if (next < now + minLead) return now + minLead;
  if (next > now + maxLead) return now + lookahead;
  return next;
}

export class BrowserAudio {
  private ws: WebSocket | null = null;
  private ctx: AudioContext | null = null;
  private nextTime = 0;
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
    this.nextTime = 0;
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
          this.nextTime = 0; // resync à chaque changement de format
        }
        // audio_mode / audio_lag : informatifs, rien à faire
      } catch { /* trame ignorée */ }
      return;
    }
    const samples = new Float32Array(e.data as ArrayBuffer);
    if (samples.length > 0) this.play(samples);
  }

  private play(samples: Float32Array): void {
    if (!this.running) return;
    const ctx = this.ensureCtx();
    const frames = Math.floor(samples.length / this.channels);
    if (frames === 0) return;
    const buf = ctx.createBuffer(this.channels, frames, this.rate);
    for (let ch = 0; ch < this.channels; ch++) {
      const d = buf.getChannelData(ch);
      for (let i = 0; i < frames; i++) d[i] = samples[i * this.channels + ch];
    }
    const src = ctx.createBufferSource();
    src.buffer = buf;
    src.connect(ctx.destination);
    // #321: resync doux si retard (le lookahead de 120 ms cree un trou audible)
    this.nextTime = nextStartTime(this.nextTime, ctx.currentTime);
    src.start(this.nextTime);
    this.nextTime += buf.duration;
  }
}
