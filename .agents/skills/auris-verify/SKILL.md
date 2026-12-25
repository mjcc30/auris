---
name: auris-verify
description: Prove an Auris bug or fix on a real, isolated Auris instance (release build, free port, fresh data dir, generated or real audio) then on every real machine available, and report before/after measurements. Use before coding a bug fix (reproduce and measure the cause) and before opening the PR (prove the fix).
---

# auris-verify — measure on a real instance

A test that simulates the cause you assume is not proof. Reproduce with real
data, measure, and put the numbers in the PR body. Works from any backend:
everything below is a shell command.

Every change is tested before AND after, at two levels:

1. **Isolated local instance** (sections 1 to 3): any agent, unattended
   included. Its closing comment lists what remains to be tried on the real
   machines.
2. **Real machines** (section 4): the orchestrator, or an agent the owner
   drives, before the pull request is presented as ready.

## 1. Start an isolated instance

At this level, never use the user's data, port 3000 or another machine.

```bash
# Always build and store temp data under D:/projects/auris (or $AURIS_BUILD_DIR), never on C: or inside the repo.
BUILD_ROOT="${AURIS_BUILD_DIR:-D:/projects/auris}"
T="$BUILD_ROOT/verify-after-$$"
D="$T/data"
mkdir -p "$D"
CARGO_TARGET_DIR="$T/target" cargo build --release -p auris
# --host does not cover MPD, DLNA and Cast: switch them off before the first start.
# Auris then finds a config.toml and adds NO default source: see section 2.
# Without `volume`, a fresh instance starts at 80: too loud for a real output.
printf 'mpd_port = 0\nvolume = 10\n[settings.network]\ndlna_renderer = false\n[settings.cast]\nenabled = false\n' > "$D/config.toml"
"$T/target/release/auris" serve --no-open --no-auto-update --port 8799 --host 127.0.0.1 --data-dir "$D" &
AURIS_PID=$!
until curl -sf http://127.0.0.1:8799/api/system/info >/dev/null; do sleep 1; done
```

To measure "before", build `origin/main` in a second worktree under
`$BUILD_ROOT/wt-before-$$` into its own target dir (`$BUILD_ROOT/verify-before-$$/target`)
and run it the same way on 8798.

## 2. Give it audio

The instance starts with no source at all: add each one the test needs, or its
links fail and look like a regression.

- **Generated files** (no network): `ffmpeg -f lavfi -i sine=frequency=440:duration=120 -ar 44100 -ac 2 "$D/music/sine.flac"`,
  then add the folder as a source:
  `curl -s -X POST http://127.0.0.1:8799/api/sources -H 'content-type: application/json' -d '{"id":"test","name":"Test","kind":"local","path":"<absolute path of $D/music>","enabled":true}'`
  and play `src://test/sine.flac`.
- **Real remote source** (the bug's own data): add it with the same route:
  - `{"id":"archive","name":"Archive","kind":"archive","enabled":true}`, then play
    `src://archive/file/<identifier>/<file name>`
  - `{"id":"youtube","name":"YouTube","kind":"youtube","enabled":true}` (needs yt-dlp)
  - `{"id":"deezer","name":"Deezer","kind":"deezer","enabled":true}` (30 s previews)

  A Spotify link needs `youtube` or `archive`: its tracks play from a copy found
  there or in the library, never from `deezer`. A plain `http(s)://` URL needs no source.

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

## 4. Test on the real machines

Available, by kind only: this file is public, so addresses, host names, logins
and device serials stay in the secret manager.

- Windows PC with a USB sound card; Debian under WSL (x86_64)
- Raspberry Pi (arm64) with a USB DAC and a real library
- NAS (arm64); umbrelOS (x86_64); Volumio (reference, read-only)
- Android emulator with the real Chrome; Playwright Chromium, WebKit and Firefox

Use every one the change can touch:

| Change | Test |
|---|---|
| Audio, sources | Real links (YouTube, Spotify link, Deezer, archive.org) on a real DAC at low volume: play past the start of the track, then let the next one start by itself |
| Library | A COPY of the real library; never scan the original |
| Interface | Android emulator, WebKit and Firefox against a real server |
| Files and folders | Linux and Windows |
| Every fix | The new tests also run against the old code, and must fail there |

Safety:

- Read the state of the Auris in service first; check it is the same at the end.
- Run a temporary binary from its own folder, with its own data folder, the
  `config.toml` and the flags of section 1, the sources of section 2, and its
  own port on 127.0.0.1 (SSH tunnel for a browser).
- Before playing on a real output, check that `volume` in `/api/state` is the low
  value of that `config.toml`: a fresh instance without it starts at 80.
- Whatever the settings, the DLNA discovery socket (UDP 1900) and the multiroom
  beacon (UDP 3011) stay open: the temporary instance can show up as a peer of
  the Auris in service. Keep the run short and stop it as soon as it is measured.
- No sudo, install, update or restart, and no settings change of the Auris in
  service. Never write to the real music. Few calls to YouTube.
- On the NAS, keep the load small and watch the memory.
- Stop only what you started, then delete the folder.
- Anything beyond these rules needs the owner's agreement first.

Traps:

- Adding a source by hand is refused while its folder is missing. A server that
  starts without the folder of a declared source keeps the source and uses it once
  the folder is back (#1012); a version before #1012 does not start.
- A mock of yt-dlp hides real failures: #1035 was found only with real links.

## 5. Stop and report

```bash
kill $AURIS_PID; rm -rf "$T"        # removes both temp data dir and target dir
```

Stop only what you started. In the PR body, write a before/after table per
machine: the command, the numbers, and what changed. "Not tried" may only name
what we do not own (for example Safari on an Apple device) or what was refused,
with the reason. Never present an assumption as a measured cause.
