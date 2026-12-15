// Plays one URI on a running Auris through the browser output (/ws/audio) and
// measures what a listener gets: start delay, real-time ratio, silence holes.
// Usage: BASE=http://127.0.0.1:8799 node probe-stream.mjs <uri> [seconds]
// Switches the instance to browser output: use it on a test instance only.
const BASE = process.env.BASE || "http://127.0.0.1:8799";
const uri = process.argv[2];
const secs = Number(process.argv[3] || 60);
if (!uri) {
  console.error("usage: BASE=http://host:port node probe-stream.mjs <uri> [seconds]");
  process.exit(2);
}

async function api(path, body) {
  const r = await fetch(BASE + path, body === undefined ? {} : {
    method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body),
  });
  const t = await r.text();
  if (!r.ok) throw new Error(`${path} -> ${r.status} ${t.slice(0, 300)}`);
  return t ? JSON.parse(t) : null;
}

await api("/api/player/output", { mode: "browser" });
let rate = 44100, ch = 2, frames = 0, first = 0, firstSound = -1, zeroRun = 0;
const holes = [];
let minLead = Infinity;
const ws = new WebSocket(BASE.replace("http", "ws") + "/ws/audio");
ws.binaryType = "arraybuffer";
ws.onmessage = (e) => {
  if (typeof e.data === "string") {
    const m = JSON.parse(e.data);
    if (m.type === "audio_spec") { rate = m.rate ?? m.sample_rate ?? rate; ch = m.channels ?? ch; }
    return;
  }
  const f = new Float32Array(e.data);
  const n = f.length / ch;
  if (!first) first = performance.now();
  for (let i = 0; i < n; i++) {
    let silent = true;
    for (let c = 0; c < ch; c++) if (f[i * ch + c] !== 0) { silent = false; break; }
    if (silent) { zeroRun++; continue; }
    if (firstSound < 0) firstSound = frames + i;
    // A hole: >= 10 ms of digital silence after the first sound.
    else if (zeroRun >= rate / 100) holes.push([+((frames + i - zeroRun - firstSound) / rate).toFixed(3), zeroRun]);
    zeroRun = 0;
  }
  frames += n;
};
await new Promise((r) => (ws.onopen = r));
const t0 = performance.now();
await api("/api/player/play", { uri });
const timer = setInterval(() => {
  if (!first) return;
  const lead = frames / rate - (performance.now() - first) / 1000;
  if (performance.now() - first > 5000) minLead = Math.min(minLead, lead);
}, 1000);
await new Promise((r) => setTimeout(r, secs * 1000));
clearInterval(timer);
await api("/api/player/stop", {}).catch(() => {});
ws.close();
const wall = first ? (performance.now() - first) / 1000 : 0;
console.log(JSON.stringify({
  uri,
  first_audio_after_s: first ? +((first - t0) / 1000).toFixed(2) : null,
  received_audio_s: +(frames / rate).toFixed(1),
  wall_s: +wall.toFixed(1),
  realtime_ratio: wall ? +((frames / rate) / wall).toFixed(3) : 0,
  min_lead_s: minLead === Infinity ? null : +minLead.toFixed(2),
  silence_holes: holes,
}));
