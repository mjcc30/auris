---
name: auris-verify
description: Prove an Auris bug or fix on a real, isolated Auris instance (release build, free port, fresh data dir, generated or real audio) and report before/after measurements. Use before coding a bug fix (reproduce and measure the cause) and before opening the PR (prove the fix).
---

# auris-verify — measure on a real instance

A test that simulates the cause you assume is not proof. Reproduce with real
data, measure, and put the numbers in the PR body. Works from any backend:
everything below is a shell command.

## 1. Start an isolated instance

Never use the user's data, port 3000 or a device on the network.

```bash
# Always build and store temp data under D:/projects/auris (or $AURIS_BUILD_DIR), never on C: or inside the repo.
BUILD_ROOT="${AURIS_BUILD_DIR:-D:/projects/auris}"
T="$BUILD_ROOT/verify-after-$$"
D="$T/data"
mkdir -p "$D"
CARGO_TARGET_DIR="$T/target" cargo build --release -p auris
"$T/target/release/auris" serve --port 8799 --host 127.0.0.1 --data-dir "$D" &
AURIS_PID=$!
until curl -sf http://127.0.0.1:8799/api/system/info >/dev/null; do sleep 1; done
```

To measure "before", build `origin/main` in a second worktree under
`$BUILD_ROOT/wt-before-$$` into its own target dir (`$BUILD_ROOT/verify-before-$$/target`)
and run it the same way on 8798.

## 2. Give it audio

- **Generated files** (no network): `ffmpeg -f lavfi -i sine=frequency=440:duration=120 -ar 44100 -ac 2 "$D/music/sine.flac"`,
  then add the folder as a source:
  `curl -s -X POST http://127.0.0.1:8799/api/sources -H 'content-type: application/json' -d '{"id":"test","name":"Test","kind":"local","path":"<absolute path of $D/music>","enabled":true}'`
  and play `src://test/sine.flac`.
- **Real remote source** (the bug's own data): add it with the same route
  (for archive.org: `{"id":"archive","name":"Archive","kind":"archive","enabled":true}`) and play
  `src://archive/file/<identifier>/<file name>`. A plain `http(s)://` URL also plays.

## 3. Measure

- Player state: `curl -s http://127.0.0.1:8799/api/state` (`status`, `position_secs`, `duration_secs`).
- What a listener hears: `BASE=http://127.0.0.1:8799 node tools/probe-stream.mjs '<uri>' 90`
  prints the start delay, `realtime_ratio` (1.000 = no stall), `min_lead_s`
  (below 0 = the listener ran dry) and the silence holes with their position.
  A hole at the same position on a second, cached play is in the recording:
  confirm with `ffmpeg -i file -f f32le -` rather than calling it a bug.
- Logs: the server's stderr; `RUST_LOG=debug` for more.
- Feature without audio: the REST call or UI flow of the acceptance criterion,
  with the response or a Playwright screenshot.

## 4. Stop and report

```bash
kill $AURIS_PID; rm -rf "$T"        # removes both temp data dir and target dir
```

Stop only what you started. In the PR body, write a before/after table: the
command, the numbers, and what changed. If you could not measure, say so and
why; never present an assumption as a measured cause.
