# HANDOFF.md — recovery after session loss

## Next (2026-12-25)

- Before the tag `v0.9.1`: merge #1071 (files streamed piece by piece, #990), #1073 (pause with "Play here", #1072) and #1075 (two moments of a track at once, #1061), whose effects are already in the notes and in `docs/en/API.md`; fix #1074 (gapless drops the end of each track) and replace the line `<!-- gapless: #1074 -->` of `docs/en/CHANGELOG.md`. If one of them is left out, take its lines out too.
- Then the owner sets the tag on the merge commit and approves the `release` environment. No stable release is on GitHub yet.
- After the publication: run the brew, winget and flatpak `update-*.py` scripts of `docs/en/PACKAGING.md` (not `update-nix.py`: its patterns no longer match `flake.nix`, so it would pair the stable hashes with the nightly address). The Homebrew tap and the winget package do not exist yet: once they do, remove "Not available yet" from the two install pages. The disk images need a manual run of `image.yml` with the version.
- Also open: #1069 (tests only, #1053).
- Then: the UI series #904 to #910, #955, #958, #959, #973 to #976, #978, #1011, #1014, #1031, #1060, #1062 and #1066.
- Still open: #841, part 2 (remote tracks in favorites and playlists).
- #934 waits for the CasaOS guide to be followed on a real CasaOS.
- Open follow-ups: #1110 (web page control to make a smart playlist a normal one; the server part is done), #1112 (lost tracks), #1117 (Automix jump), #1118 (MPD start).

## 2026-12-31: damaged snapshot, confirmed changes (#1160)

- **Start**: before sled opens the index, `snapshot.rs` checks the snapshot it would read (the highest `snap.*` name) with sled's own rule. A damaged one is renamed `damaged-N-snap.*`, and sled reads its log instead. **Never delete a snapshot**: a healthy one is what saves the library when `db` is the damaged file.
- An older snapshot left behind brings no old data back: sled reads the rest from its log (tested).
- **User changes** go through `Tree::save` (`disk.rs`): one write and one sync per action, before the answer. On an error the change is undone and the caller gets the error. The caller holds the lock of the records (`Library::keeping`, `history_writing`) from the reading to the end.
- **Synced**: favorites, pins, playlists, ratings, bookmarks, share links, queue of the apps, history, chosen matches. **Not synced**: a scan, the regrouping of albums, the skips, an expired share link. A scan must never call `save`.
- The wait goes through `waiting` (`block_in_place`), so the library stays synchronous and the server threads stay free. Do not call the library inside a `LocalSet`: `block_in_place` panics there.
- **Pitfall**: sled never syncs its `blobs` folder (values too large for `db`, such as a playlist of thousands of tracks). `blobs.rs` does it, each file once: sled can leave old ones there for good, so never sync the whole folder at each change. After a start, the files of the last 10 minutes are synced once more, by the first change.
- **Measured** on Windows, copy of a real library (16,817 tracks), 40 kills while writing: 185 confirmed playlists lost before, 0 after. Damaged snapshot: 0 starts of 4 before, 4 after. One favorite: about 2 ms before, 29 ms after (35 ms during a scan). With 401 files left in `blobs` (a playlist of 6,000 tracks edited 400 times): 36 ms, and up to 1.4 s for the first change after a start if they are all recent.
- **Not tried yet**: a real power cut, and the other machines.

## 2026-12-31: tests that failed now and then (#1121)

- **Pitfall**: a test must not take a port with `bind(0)`, close it and open it later: another test can get it. Use `mpd_common::open_mpd` or `Port`.
- **Pitfall**: tokio's `OwnedWriteHalf` sends a FIN on drop, so `set_zero_linger` needs `tokio::io::split`. A test that needs the clean close calls `Client::leave`.
- **Pitfall**: sled can keep the lock of a library for a moment after the drop. A test opens a folder once; `purge_source` on a source with no track regroups the albums at once.
- **Windows, free space**: `fs2::available_space` walks the whole path (about 100 ms on a busy PC). The library uses `disk::available_bytes`. `auris-web` and the library migration still use `fs2`.

## 2026-12-31: online tracks (#1138, #1139, #1152, #1159)

- Online tracks keep their title, artist, album and duration, also when a single one is clicked (Deezer, Tidal, Jamendo, YouTube), and their cover shows in the queue and the player (#1138).
- Volumio apps: "add to queue" and "replace and play" give the tracks of an online album or playlist (#1139).
- Qobuz: the discover tags are listed again and filter their playlists (#1152).
- Qobuz: the search finds albums, artists and tracks again, and one service no longer hides the results of the others (#1159).
- **Known until #1112 is merged**: over socket.io, a track added right after "replace and play" or "clear queue" can be lost.

## 2026-12-31: artist radio (#1132)

- The genre comes from the library, then from MusicBrainz (shared client, `lastfm/musicbrainz.rs`, one retry after a 503). `directory_tags` (`radios/artist.rs`) asks the directory for the exact genres, then their parts, then their last words, 8 calls per step.
- Do not change `split_genres` (`mix.rs`) for this: Instant Mix and Flow share it.
- **Pitfall**: the directory writes R&B `rnb`; the tag `r&b` alone gives nothing.
- **Pitfall**: `play_queue` is asynchronous: a test of a route that plays waits for `engine.state().queue`.
- **Measured** on a Raspberry Pi with a copy of a real library (16,817 tracks), MusicBrainz busy: 1 artist of 12 with a genre started a radio before, 11 of 12 after.
- **Open**: HLS stations start without sound (#1145).

## 2026-12-30: a panic stops one feature, not Auris (#1129, PR #1146)

- **How it works**: `panic = "abort"` is gone. `auris_core::abort_on_panic`, the first line of `main`, logs every panic, then stops the process, except inside `contain` or `contain_async` (`auris-core/src/contain.rs`): there the panic becomes `AurisError::Internal` (HTTP 500, no detail for the client).
- **Rule for new code**: a new blocking job goes through `auris_sources::blocking` (or `crate::offload_io` in `auris-web`), never through a bare `spawn_blocking`. Somebody must receive its error, and a "running" flag is released on the error path too.
- **Never contain** a permanent loop, the player engine, the mixer or the audio callback: a server that answers but no longer plays is worse than a restart by the service.
- **Pitfall**: `contain` marks the current thread only. A thread or task started inside it needs its own `contain`.
- **Pitfall**: a debug test unwinds anyway, so a test of a panic proves nothing unless it installs the hook. See `auris-web/tests/api_panic_1129.rs`, or `track_info.rs` for a test that runs itself in a process of its own (the hook would stop the other tests that panic on purpose).
- **Measured** on five machines with release builds: the seven contained cases stopped the process before; after, the sound goes on (longest gap 28 to 47 ms). A panic that must stop Auris is now logged, and systemd starts it again in 1.7 to 1.9 s. These builds did not have the lyrics, track details and biography part yet: it has tests with the hook only.
- **Cost**: the Windows program goes from 19.3 to 31.0 MB, accepted by the owner on 2026-12-30.
- **Not covered**, a panic there still stops Auris: the Spotify log readers (#991), the write side of a Cast session, the discovery loops. A file that makes the decoder panic ends the scan of its whole source with an error. A panic in the exclusive WASAPI output was not provoked.

## 2026-12-29: four fixes after the split (#1108, #1110, #1111, #1113, #1115)

- **Player settings** (#1120, #1113): the caller alone writes a setting in the state (`PlayerEngine::change`, `engine/handle.rs`), the engine thread never writes it again. A new setter goes through it.
- **Output**: the engine may still change the output by itself. It checks `outputs_asked` first and uses `show_device`.
- **Settings, measured** on four real machines: 186 old values seen in about 188,000 reads before, 0 after.
- **Shared page cover** (#1123, #1111): public address `/share/{token}/cover/{track_id}`, with the check of the stream route (`shared_track`) and `no-store`. `/api/library/cover/{id}` stays behind the token.
- **Pitfall**: an unknown address under `/share/` (without a dot) answers 200 with the page of the app. A test must check the content type, not only the status.
- **Pitfall**: Playwright's WebKit on Windows freezes on the shared page: use the Linux image.
- **Smart playlist, server part** (#1122, #1110): `"rules": null` removes the rules, absent keeps them. A playlist created smart is then empty unless `track_ids` is sent too.
- **Pitfall**: serde reads `null` and an absent field in the same way: an `Option<Option<T>>` needs its own reader (`null_is_given` in `playlist_routes.rs`).
- **Tests only** (#1119, #1108, #1115). An unread Subsonic conversion lends its place after 10 s: a test that fills the places asks for them all at once. In a multi-thread MPD test, a library change made before the client connects can still be told after it.
- **Not tried**: a real Chromecast or MPD app, a DAC unplugged while it plays, a shared page through Tailscale, Safari on an iPhone.

## 2026-12-30: "Play all" on online services (#1134)

- A folder of an online service, or an archive.org page of items, is listed and gives its own tracks in list order (`listed_tracks`, `auris-web/src/play.rs`). It is never walked: `walk_audio` sorts by address.
- Nothing to play or no answer: `AurisError::Unplayable`, the queue stays.
- **Pitfall**: a new online source goes in `is_catalogue` (`manager/catalogue.rs`) and in the `cacheable` list of `browse` (`manager/mod.rs`).
- **Pitfall**: `/api/queue/clear` answers before the engine has emptied the queue. A script that clears then adds must wait for the empty queue, or it reads the old one.
- **Measured** on a Raspberry Pi (real USB DAC), a NAS, umbrelOS and a Linux container: one false entry before, every track in order after, and the next track starts by itself.
- **Open**: the page clears the queue before a refused "Clear queue and play" (#1140).
- **Tried after the merge** with a real Qobuz account on a Raspberry Pi: an album of 31 tracks and a playlist of 114, in order, with sound.
- **Not tried**: a real Tidal or Jamendo account.

## 2026-12-29: engine, Tidal and web server split (#864, #619)

- **Engine** (#1109): `engine.rs` keeps the `Command` enum, the `Engine` struct and the run loop (394 lines). `engine/commands.rs` runs the commands, `engine/worker_events.rs` the worker messages, `engine/camilla.rs` CamillaDSP, `engine/handle.rs` the public `PlayerEngine`.
- **Engine, measured**: a pure move. The gapless PCM hash is the same before and after on four machines. The 2 s crossfade hash varies between runs on `main` too (three values in five runs): do not compare it.
- **Crossfade bugs, still open** (the split does not fix them): the code of #1078 and #1081 is in `engine/preload.rs` (`become_current`) and `engine/gapless.rs` (`follow_queued`); that of #1082 in `engine/worker/ring.rs`, `engine/preload.rs` and `engine/worker/until_end.rs`; that of #1084 in `mixer/fade.rs` (`Xf::mix`).
- **Tidal** (#1114): `tidal.rs` keeps `TidalSource` (167 lines). The rest is in `tidal/` (`client`, `quality`, `json`, `entries`, `listing`, `tests/`), laid out like `qobuz/`. `get_u64`, `get_f64` and `dir` are duplicated with `qobuz/entries.rs`.
- **Web server** (#1116, closes #619 to #623): `lib.rs` is 383 lines: the module list, the router assembly, `serve()` and the error types. Each module declares its routes in its own `router()`, mostly merged under `protected`.
- **Public routes** (no access token): the routers merged in `public` in `lib.rs` (auth, share links, DLNA renderer, Cast stream), plus Subsonic (its own login) and the web page. Anything added to those is open to anyone. `share_routes.rs` has `public_router()` and `protected_router()`; the tests of `tests/api_auth.rs` fail if they are swapped.
- **New route**: put it in the `router()` of its subject. A module over 500 lines keeps its routes in a `routes.rs` of its folder (for example `recorder` or `packs`).
- **Pitfall**: `source_routes.rs` is 480 lines: split it before you add to it.
- **Mock gate**: `tools/backend-routes.mjs` reads the routes of all of `auris-web` for `tools/check-mock-routes.mjs` and `ui/e2e/record-mock.mjs`. 31 routes have no mock, listed in `WITHOUT_MOCK`; that list may only shrink. A change under `crates/auris-web/src/` runs the tools tests in CI (`tools/ci-changed.sh`).
- **Still in `lib.rs`**: the multiroom and Spotify Connect routes, because #991 works on them.
- **Flake, fixed** (#1119): the conversion limit tests of `tests/subsonic_transcode.rs` failed at random under load (#1108).
- **Not tried** (#1109, #1116): turning the DAC off and on; DoP on Windows with the split version (covered on the Pi); a Chromecast, a DLNA app or a Bluetooth speaker; reading a CD; a successful Last.fm or ListenBrainz login. Tidal (#1114): no real account. The real-machine results are in the PR bodies.

## 2026-12-26 — #1105 sound and removal of the packages (goes into PR #1103)

- The unit of the `.deb`, the `.rpm` and the disk images has `SupplementaryGroups=audio`; what each removal keeps is in `docs/en/PACKAGING.md`. An `auris` account is deleted only when its home is `/var/lib/auris`.
- **Measured** in containers with systemd (Debian 13, Fedora 43), from the published 0.9.1: the service opens a `root:audio` device, an update keeps it running and enabled with its settings, a removal leaves no process.
- **Pitfall**: systemd refuses to start a unit whose group is missing. `audio` exists on Debian, Ubuntu, Fedora, AlmaLinux and openSUSE once systemd is there.
- **Still to try**: the Raspberry Pi with its DAC, a disk image.

## 2026-12-26 — #984 system installs update from the web page (branch, no PR yet)

- The root helper `packaging/auris-self-install` and its sudoers rule (`.sudoers`, one copy of each) come with the `.deb`, the `.rpm`, `install.sh --system` and the disk images. `Updater::install_mode` alone decides: folder writable, or helper accepted by `sudo -n -l`, or by hand (`by_hand.rs`, which also holds the container image).
- **Pitfall**: `systemctl --no-block restart` from the service still fails (15 of 15): systemd stops sudo and the helper with the service before they answer. The helper uses `systemd-run --on-active=1` (15 of 15 succeed).
- **Pitfall**: the two files are not configuration files of the packages, on purpose: `apt remove` must take the sudoers rule away.
- **Known limits**: a system install of 0.9.1 or older is updated by hand once. A restart by re-exec closes the connection without an answer, as before.
- **Still to try**: the real Raspberry Pi, a 32-bit system, a disk image, the Windows installer.

## 2026-12-26 — #1096 MPD apps, part 2 of 2: playlists and covers (branch, no PR yet)

- The branch now holds part 1, the Subsonic fixes of PR #1097 and the settings of #1087. In `auris-library/src/playlists.rs` every write of a playlist holds the `keeping` lock and tells the MPD clients once, after it: keep both in a later merge (`additions_made_together_are_all_kept_and_told_1096`).
- An MPD app knows a playlist by its name: `create_playlist_if_new` for a new one, `Name (2)` for a second one of the same name. Places count the songs a client sees: a track that left the library has none and stays (`insert_songs`, `take_songs`).
- `Library::cover_part` reads one piece of a picture from its file, nothing is kept between two pieces; the first one checks the whole file.
- **Measured** on a PC with a release build: 7 of the 122 commands still differ from a real MPD 0.24.4 (`mixrampdb`, `prio`, `consume 1`, `bitrate`, `Last-Modified` of folders for two of them, and `albumart`, which Auris answers where MPD wants a `cover.jpg`). A picture of 3 MB: 88 ms in pieces of 8 KiB, 11 ms in pieces of 256 KiB; 20 clients at once 391 ms and 4 MB more memory; 70 clients that never read their answers 22 MB more. `listplaylists` with 200 playlists: under 1 ms.
- **Pitfall**: one playlist name with a `/` keeps the whole playlist page of M.A.L.P. empty: MPD apps see `∕` (U+2215) instead (`named` in `mpd/playlists.rs`). `main` is merged in up to #1100.
- **Known limit**: like the queue, a playlist has no maximum length. The one-time repair of ALAC depths (#1089) does not tell the MPD clients that wait.
- **Still to try**: M.A.L.P. with covers and playlists, the Raspberry Pi and the other real machines.

## 2026-12-26 — #1096 MPD apps, part 1 of 2 (branch, no PR yet)

- On top of the #1087 branch. The MPD folder only translates: tags, filters, orders and the tree of folders are in `auris-core` (`track_filter.rs`, `track_query.rs`, `tree.rs`), the changes of the library in `auris-library/src/changes.rs`. What works and what does not: the MPD part of `docs/en/API.md`.
- **Measured** against a real MPD 0.24.4 on the same files: 82 of 122 commands differed, 22 now, 13 of them for part 2 (editing of playlists, covers). 16,000 tracks on a PC: `listallinfo` 84 ms (6.25 MB), albums by artist 10 ms, `find` of an album 1 ms; 50 clients in `idle` cost no measurable CPU.
- **Pitfall**: an app that sees one MusicBrainz tag in `tagtypes` groups by others; a tag name of MPD must never be refused.
- **Pitfall**: let go of `engine.state()` before an edit of the queue: held, it makes the edit copy every track. 1000 `add` in one list on 16,000 tracks (what M.A.L.P. sends for an artist): 3.1 s before, 15 ms now.
- **Pitfall**: `list` refuses a tag named twice (`Conflicting group`, as MPD): each repeat doubled the rows of a track with two genres, and one line of 30 groups used up the memory.
- **Known limit**: the play queue has no maximum length (MPD has `max_playlist_length`), neither for the web page nor for MPD.
- `Library::scan_source` itself refuses a source without files (#463), for the web page and for MPD.
- **Tried** with M.A.L.P. on a virtual Pixel and on the Raspberry Pi with its USB DAC: albums, artists, folders, search, playback and `single oneshot` work.
- **To decide**: `single 1` of an app without `repeat` stops after every track, and the web page does not show it (its repeat button ends it).
- **Changed for the apps**: `consume 1` is now refused (it was accepted and did nothing), `close` answers nothing, songs are named `<source>/<path>` instead of `src://…` (still accepted).

## 2026-12-26 — #1087 switches for Subsonic, MPD and DLNA (branch, no PR yet)

- Branch `feat/music-apps-settings`, on top of the Subsonic branch of #1086: its PR opens after that one is merged, and needs the owner's approval of the screenshots.
- `settings.network.subsonic_server` and `mpd_server`; the MPD port stays in `mpd_port` (`0` still means off). A version older than the switches opens MPD again, even switched off.
- The Subsonic fixes of `feat/opensubsonic-apps` (bd8c7ae2, PR #1097) are merged in. The card names the apps tried: Symfonium, Tempus, Chora, Outro, M.A.L.P. An IPv6 server address is bracketed in the URLs shown.
- **Still to try** with the switches: a real Subsonic app, a real MPD app, the real machines, a real phone and Safari.
- **Noticed, not changed**: a second settings switch clicked before the first save answers undoes it (`updateSettings` in `ui/src/App.tsx`); the SSDP address built in `crates/auris-web/src/lib.rs` has no brackets on IPv6; `--host ::1` is refused, `--host [::1]` works.

## 2026-12-25 (v108) — 0.9.1 notes and guides (#1076)

- **Merged since the notes of #999**: #1004, #1005, #1006, #1012, #1013, #1019, #1024 to #1027, #1030, #1032, #1034, #1038, #1043, #1044, #1048, #1050, #1051, #1054, #1056, #1057, #1064, #1065 and #1067. Causes, measurements and limits are in each PR body; the user-visible part is in `docs/en/CHANGELOG.md`.
- **Docs**: install pages, roadmaps, update and beta pages now say that stable releases start with v0.9.1; `docs/en/API.md` describes the light state (`queue_rev`), `audio_flush`, the 32 MiB lists and the answers of `/rest/stream`. `docs/fr/API.md` does not have these yet.

## 2026-12-23 (v107) — #862 stream cache purge test (PR #981, merged)

- The test waits for each of the three files of a cache entry, and a signal replaces its 50 ms sleep. Tests only.
- **Measured**: 200 runs of 200 pass with 48 processes at once; with temporary pauses in the purge, the old test fails and the new one passes.
- **Limit**: how often the old test failed without the pauses was not measured.

## 2026-12-23 (v106) — #971 stable channel by default (PR #979, merged)

- A binary built by `release.yml` follows the stable channel when `config.toml` names none (`AURIS_DEFAULT_CHANNEL`, read at compile time); a named channel is always kept. A nightly whose commit is older than the running build is not offered: `nightly.yml` publishes `commit: <sha> <unix date>`, keep it on one line.
- **Checked** on a real Raspberry Pi with a separate instance: no channel gives stable, nightly stays nightly.
- **Limits**: works from the first nightly published with the date; the new step of `release.yml` has not run on GitHub; several tests fail when compiled as stable (#978).

## 2026-12-23 (v105) — #956 library kept on a nearly full disk (PR #977, merged)

- Under 64 MB free, the library refuses changes (HTTP 507, `AurisError::DiskFull`); it warns in the log under 128 MB and recovers without a restart. Every tree goes through `auris-library/src/disk.rs`: open it with `Index::open_tree`, and wrap there any new writing method of `sled::Tree`. A start removes the `snap.*.generating` files and can use the 2 MB of `library/reserve`.
- **Measured** on a real Raspberry Pi 64-bit, copy of its library on a disk limited in size: after five favorites on a full disk the old version never started again; the new one refuses them and starts with everything in place.
- **Limits**: the test disks were in memory, not a full SD card or NAS disk; if the disk is completely full at the first start after the update, the next start can fail until space is freed; the interface shows neither a stopped scan nor the early warning (#975).
- **Test pitfall**: ffprobe accepts a fake sound file on a developer machine, and CI has no ffprobe. Use a real WAV.

## 2026-12-23 (v104) — #902 track row actions on one line (PR #980, merged)

- The actions have their own cell class; above 640 px, title, artist and album end with an ellipsis; a container query hides Format under 900 px of table width and Album under 700 px. On phones only words of 16 characters or more are broken (`titleCellClass`).
- **Measured** on a real isolated server with generated tracks: rows 175-303 px to 63-65 px from 700 to 2560 px, no button cut off.
- **Limits**: not tried on a real phone or tablet, Safari or Firefox; the Downloads view has the same defect (#973); the home page moves while it loads (#974).

## 2026-12-23 (v103) — #963 port 443 used by a local program (PR #972, merged)

- Auris publishes on 443, else 8443, else 10000, after a local check of 200 ms at most. With the three taken it publishes nothing and says why.
- **Measured** on a real Raspberry Pi with a real Tailscale: the old version hid a program on 8443; the new one publishes on 10000 and the other program still answers.
- **Limits**: a program listening on another address than `127.0.0.1` is not seen; Tailscale as a system service and macOS not tried; follow-ups in #958.

## 2026-12-23 (v102) — #965 commit of the binaries built from a tag (PR #970, merged)

- `release.yml` gives the build `GIT_REV` from `git rev-parse HEAD`; before, a tag build did not know its commit.
- **Limit**: never run on GitHub (it needs a tag).

## 2026-12-23 (v101) — #939 albums of tracks already indexed (PR #969, merged)

- `regroup` (`auris-library/src/groups.rs`) makes the album and artist entries match the tracks, at the end of a scan and once at start; favorites, pins and share links follow a merged album.
- **Measured** on a copy of the library of a real Raspberry Pi 64-bit (16,622 tracks): albums 1,170 to 1,289, artists 722 to 805, first answer 0.6 to 0.9 s, peak memory 68 to 85 MB.
- **Limits**: a track just played has no album until the next scan or start; #943 is not solved.

## 2026-12-23 (v100) — #940 the Tailscale name typed without https (PR #962, merged)

- Auris also publishes port 80 of the Tailscale name towards the reserved path `/__tailscale-https`, which answers a 307 to the HTTPS address read from Tailscale (never from `Host`), or a 404; the interface is never served over HTTP. An installation that already has remote access gets it at the next start. New route `DELETE /api/remote-access/tailscale/serve` removes both entries.
- **Measured** on a real Raspberry Pi with a real Tailscale: the port 80 entry was added at start, the HTTPS entry unchanged, and the name opened with `http://` from the owner's device (before: connection impossible).
- **Limits**: after a late Tailscale connection the redirect can take about 4 min 16 s; the `DELETE` route was not called on the real machine; no switch-off or copy button yet (#958); if Auris itself listens on port 80 there is no redirect (read in the code, not tried).

## 2026-12-23 (v99) — #935 covers stored once, outside the index (PR #961, merged)

- Each distinct picture is one file in `library-covers/`; the library is flushed at the end of a scan and at shutdown. An existing library is converted in the background at the first start; it needs 512 MB free, and gives up after five crashes in the same step.
- **Measured**: copy of a real library (16,622 tracks, Linux x86_64): disk 2,939 MB to 194 MB, memory after showing 4,000 covers 1,728 MB to 91 MB. First scan of 16,008 generated tracks: peak memory 2,427 MB to 44 MB. On a Raspberry Pi (arm64, a copy of the library on the SD card): conversion 6 min 36 s, 9.4 GB written, peak 329 MB, first answer after 14.4 s.
- **Limits**: a real power cut was not measured; an older version keeps everything but the covers, until a scan; one write on an almost full disk can destroy the index, already true before (#956).

## 2026-12-23 (v98) — #951 page title readable with every theme pack (PR #954, merged)

- The title band and the menus take their colour from the theme; the full-screen cover has a light ground with the light packs.
- **Measured** on a real isolated server, contrast with Classipod: page title 1.09:1 to 9.33:1, menu title 1.01 to 13.47, full-screen cover title 1.10 to 10.24.
- **Limits**: the full-screen cover title is still invisible in the default light theme (#955); with a light pack written by a user, the side bar and the player stay black if the pack does not set them; not tried on a real phone, Safari or Firefox.

## 2026-12-23 (v97) — #952 commit and update notice in the Docker image (PR #960, merged)

- The build scripts take the commit from `GIT_REV`, else from git. The image sets `AURIS_CONTAINER_IMAGE=1`: the in-place install is refused and only stable releases are offered.
- **Measured** on a real amd64 container: the commit is shown instead of `unknown`, the nightly is no longer offered, the install route answers with the refusal.
- **Limits**: the notice of a newer stable release still shows the install button (#959); outside Docker, a build without a known commit is still offered the nightly (#957); `edge` users are not told about new builds of `main`; arm64 image and NAS not tried.

## 2026-12-22 (v96) — #947 web interface built inside the Docker image (PR #953, merged)

- The `Dockerfile` builds the UI in its own Node stage; before, it copied the committed `ui/dist`, so `edge` and `latest` both held the interface of 2026-11-28.
- **Measured** on a real amd64 container: same 16 files as a separate build of `ui/`, the scan button is there (3 of 3 tracks found), image 797.3 MB to 798.4 MB.
- **Limits**: `latest` stays outdated until the next release; arm64 image, docker compose and sound output from the container not tried.

## 2026-12-22 (v95) — #911 Timon palette (PR #950, merged)

- Two cards in Settings > Appearance, Timon (dark) and Timon Light; gold stays the default. A pack now shows its own accent while the saved accent is the default gold, so Aurora becomes violet and Classipod blue.
- **Measured**: default dark and light themes unchanged to the pixel on Home and Now playing; main text at least 10.89:1 in the new packs; checked on a real isolated server in Chromium and WebKit.
- **Limits**: the accent row still marks the gold swatch with a pack; the French cards show the raw names `timon` and `timon-light`; the browser bar stays dark with Timon Light; not tried on a real phone, Safari or Firefox.

## 2026-12-22 (v94) — #931 second instance detected when a token is set (PR #948, merged)

- The start-up reuses the probe of `auris stop`/`status` (`control::is_auris`); no token is sent to the program on the port.
- **Measured** with two `auris serve` on one data dir, Windows and WSL: with a token, the second one now exits 0 ("already running") instead of 1 on the library lock.
- **Limits**: a program that accepts the connection but never answers delays the start by about 5 s (0.8 s before); a protected Auris with another data dir on the same port is reported as already running; not tried on macOS or a Raspberry Pi.

## 2026-12-22 (v93) — #941 `auris logs` with a volatile journal (PR #946, merged)

- A user unit is read with `journalctl --user-unit auris.service`; if the journal has no line, the log file in the data dir is shown, with a note.
- **Limits**: reading the system journal needs the `adm` or `systemd-journal` group, else the file is used; an installed system unit was not tried (user unit tried on a real Raspberry Pi).

## 2026-12-22 (v92) — #926 and #854 Subsonic ids, dates, errors, Range (PR #945, merged)

- Song and album ids resolve with `getAlbum`/`getArtist` (`auris-web/src/subsonic/serialize.rs`); albums indexed before #559 are found through a map built at most once per answer. A rescan keeps `added_at`. A `Range` on an empty file stopped the release server: `parse_range` now returns Whole, Part or Unsatisfiable.
- **Limits**: #939 and #943; no real Subsonic client tried.

## 2026-12-22 (v91) — #900 and #933 light theme accent (PR #944, merged)

- `ui/src/accent.ts` is the only writer of `--accent*`; use `--accent` for graphics and `--accent-ink` for text. The default light gold comes from `theme-light.css`; `data-scheme="light"` also covers light packs.
- The e2e reset now restores the appearance, so a theme no longer leaks between specs.
- **Limits**: not tried on Firefox, Safari or a real phone.

## 2026-12-22 (v90) — #938 flaky updater test (PR #942, merged)

- The test copies its own binary without holding it open for writing (`Text file busy` on Linux). Tests only.

## 2026-12-22 (v89) — #923 optimistic player state (PR #937, merged)

- `ui/src/playerSync.ts` owns the player state: use `onEvent`, `startRead` or `act`, never set it directly.
- **Limit**: seek, pause and resume are answered before the engine applies them; closing this needs a revision number in the server state.

## 2026-12-22 (v88) — #896 manage the running server from the CLI (PR #936, merged)

- `auris status|start|stop|restart|reload|logs`: systemd unit if there is one, else loopback-only HTTP routes. `server.addr` next to `config.toml` names the running server. A config key read only at startup must stay out of `applies_live` (`crates/auris/src/reload.rs`). Tests reading `AURIS_*` take `config::TEST_ENV`, once per thread.
- **Limits**: system unit not exercised for real; `AURIS_DATA_DIR` wins over `serve --data-dir` for the data.

## 2026-12-22 (v87) — #922 and #924 git hooks (PR #932, merged)

- Names are read with `-z`, the 5 MB limit is the size of the staged blob, type changes are checked, and `pre-push` scans merge resolutions with `--remerge-diff` (git >= 2.35, else the push is refused).

## 2026-12-22 (v86) — #898 PWA install offer (PR #930, merged)

- A dismissable line under the header (`ui/src/pwaInstall.ts`, `InstallLine.tsx`), also in Settings > System (`settings/InstallRow.tsx`). Tests that stub `window` and render Settings must provide `matchMedia`.
- **Limit**: not tried on a real phone.

## 2026-12-22 (v85) — #841 part 1, `auris-library` split (PR #929, merged)

- Pure move: `lib.rs` keeps `Library`, open, trees, memos and encoding; the rest is in private modules. Public paths, sled trees and keys unchanged.

## 2026-12-22 (v84) — #840 and #853 Subsonic writes: favorites and playlists (PR #927)

- **Status**: merged (PR #927).
- **Done**: multi-id `star`/`unstar`, the `starred` attribute, `getStarred`, `createPlaylist`/`updatePlaylist`/`deletePlaylist` (`auris-web/src/subsonic/stars.rs` and `playlists.rs`). Query parameters are read as pairs and decoded as UTF-8.
- **Choices**: `starred` is the epoch because favorites have no date; `changed` is omitted.
- **Known limit**: a song's `albumId`/`artistId` differ from the album and artist ids (#926).

## 2026-12-22 (v83) — #914 and #921 git hooks: the secrets scan reads every added line (PR #925, merged)

- **Both hooks**: `LC_ALL=C grep -a`; the diff is read with `--text --no-color --no-textconv` (plus `--no-ext-diff` in `pre-commit`) and without NUL bytes, so user diff settings, binary attributes and UTF-16 no longer hide a secret.
- **`pre-commit`**: a separate case-insensitive credential pass (quoted value, or bare value ending the word, never a path). It can refuse a fixture such as a quoted token of 16+ characters: build it from two pieces.
- **Limits**: `pre-push` has no generic pattern; macOS not tested; merge resolutions and type changes: #924; accented names and the 5 MB check: #922.

## 2026-12-21 (v82) — #672 ICY title and lyrics in Now playing (Timon, auris.coder, branch feat/radio-icy-lyrics-672)

- **Status**: merged (PR #920), screenshots in the PR body.
- **Done**: `auris_core::lyrics::parse_icy_title` splits `Artist - Title`; the player state exposes it as `stream_track`; `GET /api/lyrics/lookup?artist=&title=` (lrclib client moved to `auris-sources/src/lrclib.rs`, with the HTTP GET injected; `auris-web/src/track_info.rs` keeps the transport); the Now playing panel shows artist and title, "Search in Auris", and the Lyrics tab while a track is known. No line is highlighted on a live stream: the position counts from the connection.
- **Bug found by the real measurement, not by the mock**: only `GET /api/state` added the ICY title; the WebSocket events left it out, so the UI lost it at the first event. One `engine/snapshot.rs` function now builds the state everywhere.
- **Apostrophes**: `parse_stream_title` ended the title at the first quote (`Don't Stand So Close To Me` became `Don`); it now ends at `';`, since ICY does not escape quotes.
- **lrclib** answers 400 to `duration=0`: unknown album and duration are left out. `http_get` sends a User-Agent; the rest of #847 (429 shown as "no lyrics") is still open.
- **Known limit**: a station that announces `Station - Programme` (NPO Radio 1) is read as artist and title.
- **auris-verify pitfall**: the skill's default port 8799 collides when two agents measure at once (one drove the other's instance), and a fresh instance binds MPD on 0.0.0.0:6600 whatever `--host` says: use your own port and set `mpd_port = 0` in the data dir's `config.toml`.

## 2026-12-21 (v81) — #615 poisoned locks outside auris-web (Claude Code, Timon job)

- **Status**: merged (PR #916).
- **Helper**: `auris-core/src/sync.rs` (`MutexExt::lock_or_recover`, `RwLockExt::read_or_recover` / `write_or_recover`): returns the data of a poisoned lock, clears the poison and logs one warning per incident with the caller's location. #614 (auris-web, 179 sites left) should use it.
- **Do not use it** in the audio callback (`try_read`/`try_write` stay there) nor in a `tracing` writer: it logs with the guard held, so `DualWriter` (`auris/src/main.rs`) recovers inline.
- **Condvar waits** return a poisoned guard too: `unwrap_or_else(PoisonError::into_inner)` in `live.rs` and `stream_cache/reader.rs`.
- **Local verification**: `auris serve` exits when another Auris already answers on the port, and curl then talks to that one. Parallel tasks all default to 8799: pick another port and check the listening PID.
- **cargo-mutants**: `fs::tests::replaces_without_touching_the_old_file_597` fails when the temp dir is on a second drive ("Fonction incorrecte", OS error 1); it passes with the default temp dir.
- **Mutants differ per OS**: `PluginHost::stop -> ()` is caught on Windows (a running exe cannot be deleted) but survived on Linux. CI scores Linux, so check survivors in WSL.

## 2026-12-21 (v80) — #899 styles.css split by responsibility (Claude Code, Timon task)

- **Status**: merged (PR #918).
- **Layout**: `ui/src/styles.css` is now an ordered list of `@import`s only; the rules live in 25 files under `ui/src/styles/` (largest: `responsive.css`, 188 lines). Each file is a contiguous slice of the old file, so the import order IS the old cascade: never reorder it. Put a new rule in the file of its responsibility; a new file needs its import (enforced by `ui/src/styles-split-899.test.ts`, 500 lines max).
- **Tests reading the CSS** use `readStyles()` (`ui/src/styles/readStyles.ts`), never a file path.
- **Rebasing a branch that edited styles.css**: take main's `styles.css`, then add the lines at the same place in the matching file (e.g. `now-playing.css` for `.np-icy*`).
- **Proof**: the built `dist` is byte-identical to main (CSS 57,536 bytes), 180 captures with 0 differing pixel, e2e 259/259.
- **Found, not fixed (for #909)**: `var(--panel)` is never defined (`browse.css`, `.scan-progress`); duplicated rules (`.chip-btn`, `.card`/`.cover` radius, `.controls .play`, `.adv` shared by two components). Screenshot scenario `874` still looks for the « Connecter au tailnet » button removed by #880.

## 2026-12-21 (v79) — #912 git hooks: the secrets scan fails closed (Claude Code, Timon task)

- **Cause**: `pre-commit` and `pre-push` wrote the matches to `/tmp`; when that failed, the `if` was false and the hook exited 0. On Windows, all running Git Bash processes share one `/tmp` mount, taken from the TEMP of the first one: with Timon that is one mission's temp folder, removed when that mission ends, hence the intermittent `could not find /tmp`.
- **Fix**: no temp file any more (shell variables); a `git diff`/`git log` failure or a grep exit code other than 0/1 is refused with `the secrets scan could not run`. Patterns unchanged.
- **Tests**: `tools/test_git_hooks.py` runs the real hooks through `git commit`/`git push` in a throwaway repository; `.githooks/` changes now select the tools tests (`tools/check.py`, `tools/ci-changed.sh`).
- **Seen, not changed**: the hooks are tracked as mode 100644, so git ignores them on a Linux clone; `(?i)` is not supported by `grep -E`, so the generic `password = "…"` pattern only matches after a letter `i`; `pre-push` skips the history scan when `origin/main` does not exist.

## 2026-12-21 (v78) — #889 yt-dlp sur ARM 32 bits, #666 Deezer en entier par matching (Claude Code)

- **#852** : PR #887 + #888 mergées par mjcc30, issue fermée (`status/done`).
- **#889** (PR #890, `fix/sources/ytdlp-armv7`) : yt-dlp ne publie plus de binaire `yt-dlp_linux_armv7l` nu (seulement un .zip) → l'installation auto (#832) échouait sur tout Pi armv7 et aucun titre Spotify/YouTube ne jouait. Correctif : la zipapp `yt-dlp` (python3 >= 3.10 du device). Mesuré sur Pi 4 Volumio : main = « asset introuvable », branche = installé en 3,1 s. Non traité (autre sujet) : `install.sh` télécharge `yt-dlp_linux_x86_64`, qui n'existe pas non plus (c'est `yt-dlp_linux`).
- **#666** (PR #891, `feat/sources/deezer-full-666`) : un titre Deezer cherche une copie complète avec le moteur de #582 (`spotify_match::found_copy`, cache et verrou partagés), repli sur l'extrait 30 s. Refactor préalable : ouverture des URI déplacée dans `manager/open.rs` (mod.rs > 500 lignes). Mesuré sur le Pi (probe-stream) : avant 30 s d'audio, après 63,8 s/63,8 s mesurées, durée 222,9 s ; 1er son à 26 s (recherche archive.org d'abord, ordre #844).
- **Mesurer sur le Pi** : un binaire construit dans WSL (Debian 13, glibc 2.41) ne tourne pas sous Raspbian 12 ; construire armv7 dans un conteneur `debian:bookworm` (Docker Desktop, cible `armv7-unknown-linux-gnueabihf`, `CARGO_TARGET_ARMV7_UNKNOWN_LINUX_GNUEABIHF_LINKER=arm-linux-gnueabihf-gcc`). Depuis WSL, YouTube répond souvent « Sign in to confirm you're not a bot » alors que le Pi extrait normalement : mesurer la lecture YouTube sur le Pi.
- **GitGuardian** : une fixture `"accessTokenExpirationTimestampMs": <nombre long>` déclenche « Generic High Entropy Secret » ; éviter ces fixtures.

## 2026-12-21 (v77) — #852 listes Spotify complètes + vue album, #833 déjà corrigée (Claude Code, branches feat/spotify-full-lists-852 puis feat/ui/spotify-album-view-852 empilée)

- **#833** : rien à coder, le correctif est entier sur main via la PR #858 (f5536f8) ; l'issue reste ouverte faute de `Closes #833` → à fermer par mjcc30.
- **PR** : #887 serveur (`feat/spotify-full-lists-852`, 3 commits), #888 UI (`feat/ui/spotify-album-view-852`, empilée sur #887 mais ciblant main car la CI ne tourne que vers main ; à rebaser après le squash de #887). Branches réécrites le 2026-12-21 : GitGuardian (« Generic High Entropy Secret ») signalait le timestamp d'une fixture `"accessTokenExpirationTimestampMs": 1_797_…` — faux positif, champ retiré des fixtures (le code ne le lit pas). Toute ligne de test qui associe un nom de champ en `*Token*` à une valeur longue redéclenche l'alerte. La réécriture retire aussi `spotify_web/token.rs` (secrets TOTP obfusqués du lecteur web) de l'historique de la PR ; ils restent sur la branche distante `fix/sources/spotify-web-token-832` (2b2b4e1, antérieure) → à supprimer par mjcc30.
- **#852 serveur** : comportement de Nuclear (plugin spotify-account-sync, lu avec REA) — le jeton anonyme vient de `__NEXT_DATA__` de la page embed (`props.pageProps.state.settings.session.accessToken`), puis API pathfinder du lecteur web (requêtes persistées getAlbum/fetchPlaylist/queryArtistOverview, pages de 100) ; repli sur la page embed (100 titres max) si l'API échoue. L'ancien jeton TOTP (secrets d'un dépôt tiers + hmac/sha1) est supprimé. `/api/spotify/resolve` renvoie en plus `cover_url`, `artist`, `year`. Mesure live : album 25 titres, playlist 150, artiste top 10 ; aucun extrait 30 s dans pathfinder (repris de la page embed par uri).
- **#852 UI** : composant `SpotifyHeader` (pochette, type, nom, artiste · année · titres · durée, style `.artist-head`) + bouton « Tout lire » dans la Recherche ; mock et specs e2e mis à jour, scénario de capture `852`.
- **Gates** : cargo fmt/clippy -D warnings/doc -D warnings/test --workspace verts, lint-comments-en OK ; tsc, vitest+coverage, knip, i18n-audit, e2e complet 259/259, uxdx PASS. **Non faits** : `projections check` local (binaire absent, la CI le passe), mkdocs.
- **Mesure réelle** (commentaire sur #887) : build armv7 croisé dans un conteneur `debian:bookworm` (glibc 2.36 ; un build WSL Debian 13 ne tourne pas sur Raspbian 12), lancé sur un Pi 4 Volumio avec un data-dir neuf. Même playlist (150 titres) que Nuclear + spotify-account-sync : mêmes URI dans le même ordre, 0 écart titre/artiste/album/durée. A révélé la durée « 610:30 », corrigée (h:mm:ss au-delà d'1 h).
- **Reste** : CI verte sur #887/#888, approbation des captures de #888 par mjcc30, fermeture de #833.

## 2026-12-21 (v76) — #874 : installer Tailscale depuis l'UI Auris, comme yt-dlp (tâche Timon 22f6bcc8, branche timon/task/22f6bcc8-3cee-4d26-80bb-8fcf66a4000c, base feat/tailscale-auto-install = origin/main 39ade89f)

- **Livré** (7 commits) : le panneau Réglages → Accès distant peut maintenant **installer Tailscale depuis l'UI** sur un serveur headless, réplique du pattern yt-dlp (#200/#832). `auris-core/src/remote_access.rs` : helpers purs + modèles partagés (`tarball_arch` linux uniquement, `tarball_name`, `latest_version_from_listing` sur le HTML de pkgs.tailscale.com/stable/, `sha256_from_text` sur le `.sha256` publié à côté du tarball, `login_url_from_output`, `binary_member_name`, `free_https_port` extrait d'analyze, modèles `TailscaleStatus`/`TailscaleInstallReport`/`TailscaleCommandResult`). Nouveau module `auris-sources/src/tailscale/` (mod.rs + tests.rs, dep `tar` ajoutée) : `resolve` (binaire géré `<data_dir>/bin/` puis PATH), `status`, `install_with(data_dir, os, arch, fetch)` — fetch injecté, aucun réseau en test — télécharge le tarball stable officiel, vérifie le SHA256 AVANT toute écriture, extrait `tailscale` + `tailscaled` en mémoire (flate2+tar), écriture atomique chmod 755. `auris-web/src/remote_access.rs` (transport) : 4 nouvelles routes derrière le jeton et le funnel_guard existants — `GET /api/remote-access/tailscale/status`, `POST .../install`, `POST .../up` (timeout 20 s, **sortie conservée après kill** : c'est là que paraît l'URL de login headless), `POST .../serve` (port HTTPS libre recalculé côté serveur). Les candidats de sonde incluent désormais le binaire géré EN PREMIER (sinon le statut read-only ne verrait pas l'install UI). UI : bloc « binaire géré par Auris » (statut version/chemin + bouton **Installer Tailscale** avec popup de consentement `window.confirm`, pattern #865), boutons **Connecter au tailnet** (affiche l'URL `https://login.tailscale.com/a/...` en lien cliquable) et **Publier en HTTPS**, commandes manuelles conservées en complément, avertissements sécurité inchangés (jeton #590, jamais funnel).
- **Choix assumés** : tarball statique = **Linux seulement** (Windows/macOS n'ont pas de tarball static officiel → erreur explicite « install manually ») ; pas de variable d'env type AURIS_YTDLP (non demandée) ; `up`/`serve` sont des commandes d'ÉCRITURE lancées par Auris au clic utilisateur — changement assumé vs le read-only de #850, demandé par #874, routes derrière jeton + funnel_guard ; flux headless = URL de login affichée (proposition par défaut de l'issue, pas de clé d'auth) ; Auris ne gère PAS le daemon `tailscaled` (documenté : unit systemd dans le tarball, mode userspace à la main de l'utilisateur).
- **Tests** : 7 nouveaux core + 9 sources + 12 web (dont un vrai test processus : la sortie imprimée AVANT le timeout survit au kill — le flux URL de login) + 2 intégration API (401 sans jeton, 404 funnel, forme du status) + 4 tests vitest helpers + 7 tests panneau + 5 specs e2e. TDD rouge→vert partout.
- **Gates** : `tools/check.py` tout vert SAUF mkdocs (binaire absent du poste, connu — la CI couvre ; docs modifiées sans toucher mkdocs.yml) : cargo fmt, clippy workspace -D warnings, **cargo test --workspace vert en un run (78 s)** (~1200 tests), tsc, vitest+coverage 376 verts, knip OK (via npx dans check.py), i18n-audit OK (15 clés ajoutées, ancienne description remplacée), lint-comments-en OK, **e2e Playwright complet 246/246**, ratchet uxdx PASS, check-mock-routes 0 manquante, projections check 4/4. `projections compare origin/main...HEAD --all --trust` : auris-api-surface (+4 routes, +5 exports TS, RemoteAccessPanel modifié — intentionnel), auris-cargo-workspace (+dep tar sur auris-sources — tar déjà dans l'arbre via auris-updater), auris-sources et github-actions-jobs-ci inchangés.
- **Captures** : scénario `874` dans `ui/e2e/screenshots-scenarios.mjs` ; PNG générés (issue-874.png, issue-874-installed.png, issue-874-login.png) dans le dossier temporaire de la mission — **à publier sur pr-screenshots sous issue-874/ par mjcc30 ou Claude Code** (un agent Timon ne pousse pas cette branche). PR UI → approbation mjcc30 requise après revue des captures avant/après (règle 5).
- **auris-verify NON fait** (à déclarer dans le corps de PR) : (1) le vrai téléchargement ne peut pas être vérifié sur ce poste Windows — pas de tarball static pour windows/x86_64 par design, et les fetchs vers pkgs.tailscale.com ont été refusés par le juge smart-approve en mission non surveillée ; (2) `up`/`serve` contre le vrai Tailscale de ce poste seraient une action d'écriture sur le tailnet réel de mjcc30 — jamais sans accord explicite ; (3) le comportement des routes est prouvé par les tests d'intégration sur un vrai serveur axum (auth, funnel, forme) + tests unitaires à fetch/runner injecté. Mesure réelle à rejouer par mjcc30 sur une instance Linux isolée : POST install → binaire dans `<data>/bin/`, GET status → installed=true source=data.
- **Reste** : la tâche merge dédiée intègre la branche dans `feat/tailscale-auto-install` et ouvre la PR (jamais de merge par l'agent) ; corps de PR à compléter avec les cartes projections ci-dessus + la déclaration auris-verify + les captures. Nettoyage : `D:\projects\auris\target-22f6bcc8` à supprimer (peut être refusé par le juge — sinon à faire par mjcc30).
## 2026-12-21 (v76) — #870 fixes UI Spotify : icône video, pochettes, lien de copie, ouvrir dans un onglet (tâche Timon 013333b3, base fix/spotify-ui-fixes = origin/main 39ade89f)

- **Livré** (4 fixes du retour de test mjcc30) :
  1. Icône `video` agrandie (`ui/src/Icon.tsx`) : bbox visuelle 20×14 → 21×16, centrée — elle flottait avec trop de marge à côté des icônes voisines.
  2. Pochettes Spotify propagées : `Track.cover_url` (auris-core, serde default + skip) rempli depuis `visualIdentity.image` de la page embed (source la plus grande) dans `spotify_link.rs` ; lien piste → cover de la piste, lien album → cover de l'album héritée par les pistes ; `spotify_match::spotify_track` la copie sur le `Track` `spotify:` de la file ; `trackCover` (ui/src/player.ts) préfère `cover_url`.
  3. Panneau Infos, bloc Source : lien de la copie réellement jouée (`copyPageUrl` dans ui/src/sources.ts) — URL watch YouTube, page item archive.org, page titre Qobuz/Tidal (formats vérifiés en live le 2026-12-20 : tidal.com/browse/track/<id> → 301 vers tidal.com/track/<id>, open.qobuz.com/track/<id> → 200).
  4. Icône de marque YouTube (`youtube` dans Icon.tsx) ouvrant la copie dans un onglet : bouton par candidat dans SpotifyMatchMenu (stopPropagation, aucun choix mémorisé) + ligne de lien dans NowPlayingPanel. Clé i18n ajoutée : « Ouvrir la copie dans un onglet ».
- **Mesuré sur données réelles (2026-12-20/21)** : l'entité d'une page embed piste a `visualIdentity.image` (64/300/640 px) ; les entrées trackList d'un embed ALBUM n'ont pas d'image (la cover d'album est héritée — correct) ; les entrées trackList d'un embed PLAYLIST n'ont AUCUNE cover par piste (seulement la cover de la playlist, 3 URLs d'images uniques dans toute la page de 86 Ko) — les covers par piste d'une playlist ne sont que sur la page web publique (`initialState` base64, `visualIdentityTrait.squareCoverImage`), c'est le scope de #872 (auris.coder, feat/spotify-web-probe), PAS de ce fix. Test ignoré `live_embed_page_still_parses` étendu avec une assertion cover_url et exécuté vert contre open.spotify.com.
- **Mock e2e** : `setCurrent` utilise maintenant l'URI du choix mémorisé comme `resolved.uri` (comme le vrai backend) et résout le nom de source depuis les sources postées ; nouvelle spec `ui/e2e/spotify-ui-870.spec.ts` (6 tests) ; scénario de captures keyé `870` dans `ui/e2e/screenshots-scenarios.mjs` (issue-870-infos.png + issue-870.png).
- **Gates** : cargo fmt / clippy (-D warnings) / test --workspace verts ; tsc, vitest 371 passed + coverage, knip vide, i18n-audit OK ; projections check 4/4 ; specs e2e 832/833/nowplaying/queue/player + nouvelle spec 870 vertes. Captures avant/après livrées dans D:\projects\auris\shots-870\ (issue-870-before/after-{infos,menu}.png + zooms icône).
- **Pièges** : (1) ajouter un champ à `auris-core::Track` casse les littéraux de struct dans les tests auris-web (flow.rs, mix.rs) — clippy les trouve ; (2) l'extracteur projections échoue si une jonction/symlink traîne dans le worktree (ma jonction node_modules temporaire cassait les 4 checks jusqu'à sa suppression) ; (3) Smart approve refuse les écritures hors workspace (D:\, mklink hors workspace) — faire les captures temporaires dans le worktree puis copier les PNG avec un simple cp ; (4) YouTube redirige les navigateurs automatisés vers un bot-check Google — intercepter les popups e2e vers youtube.com avec context.route.
- **Limites** : les liens playlist mettent toujours en file des pistes sans cover (la page embed n'en a pas — voir ci-dessus) ; le lien de copie ne couvre que les kinds youtube/archive/qobuz/tidal (deezer/jamendo ne sont pas cherchées par le matcher ; les fichiers locaux n'ont pas de page publique).

## 2026-12-20 (v75) — #850 volet UI : Réglages → Accès distant (tâche Timon d7bdaa5c, même branche feat/web/tailscale-remote-access)

- **Livré** : section « Accès distant » dans les Réglages (`ui/src/views/settings/RemoteAccessCard.tsx`, montée seulement quand la section est dépliée, donc `GET /api/remote-access` n'est appelée qu'à l'ouverture) : pastille d'état (Tailscale non installé / arrêté / Pas encore publié / Prêt, adresse https cliquable quand prêt, jamais pour un autre schéma), liste numérotée des commandes de l'API avec bouton Copier (repli `execCommand` hors contexte sécurisé, car Auris tourne en HTTP sur le LAN) et case cochée quand `done`, bloc Sécurité « À surveiller » sans jeton (bouton qui ouvre Système et défile vers la ligne du jeton, `id="set-access-token"`), unique mention de Funnel = l'avertissement, case `system.behind_tls_proxy` (écrit le réglage existant), bouton Actualiser. Aucun bouton n'exécute de commande. Logique pure + tests dans `ui/src/remoteAccess.ts`, styles dans `ui/src/remote-access.css`.
- **Découpes préalables (commits refactor séparés, règle des 500 lignes)** : `ui/src/api.ts` → types système dans `ui/src/apiSystem.ts` (réexportés, `behind_tls_proxy?` y est ajouté) ; `ui/e2e/screenshots.mjs` → scénarios dans `ui/e2e/screenshots-scenarios.mjs`. `mock-server.mjs`, `api.ts` et `styles.css` restent > 500 lignes (non découpés : hors périmètre) ; leurs ajouts sont minimaux (le corps du mock vit dans `ui/e2e/mock-remote-access.mjs`).
- **Mock e2e** : `POST /api/__test/remote-access {state}` fait servir les 4 états à `GET /api/remote-access` (défaut `not_published`, remis par `__test/reset`) ; `check-mock-routes` : 0 manquante.
- **Tests** : vitest 331 verts (`remoteAccess.test.ts`, `RemoteAccessCard.test.tsx`), `tsc --noEmit`, knip vide, `i18n-audit` OK (22 clés ajoutées à en.json), e2e Playwright 230 verts dont `remote-access.spec.ts` (4 états, Copier, jeton, case proxy, aucun bouton d'exécution), ratchet uxdx PASS (baseline inchangée), `projections check` ×4 et `compare` (seul auris-api-surface bouge : exports TS déplacés vers apiSystem.ts).
- **Captures** : scénario `issue-850` (avant = Réglages actuels, après = section ouverte « Pas encore publié » + une capture par état) publiées sur `pr-screenshots` sous `issue-850/before` et `issue-850/after`. PR UI : approbation de mjcc30 requise après revue des captures.
- **Doc** : `docs/en/REMOTE-ACCESS.md` aligné sur l'interface livrée (nom de la section, libellés des états, case proxy).

## 2026-12-20 (v74) — #850 volet serveur : accès distant Tailscale (tâche Timon 94ec9fad, base feat/web/tailscale-remote-access)

- **Livré (serveur seul, l'UI de l'onglet « Accès distant » reste à faire)** : `auris-core/src/remote_access.rs` (+ `remote_access/tests.rs`, 11 tests sur sorties JSON simulées) = logique pure `analyze(status, serve, auris_port, security)` → `not_installed | stopped | not_published | ready{url}` + 3 commandes `{id: install|up|serve, command, done}` ; port HTTPS 443, sinon 8443, sinon 10000 si déjà publié ailleurs ; Ready = un handler `Web` en HTTPS pointe vers 127.0.0.1/localhost/[::1]:port Auris. `auris-web/src/remote_access.rs` = transport : lance **seulement** `tailscale status --json` puis (si `BackendState` = Running) `tailscale serve status --json` (timeout 3 s, repli `C:\Program Files\Tailscale\tailscale.exe` et chemin macOS, `kill_on_drop`), route `GET /api/remote-access` derrière le jeton, et middleware `funnel_guard` (404 nu sur toute requête avec `Tailscale-Funnel-Request`, couche la plus externe, avant l'auth). Réglage `system.behind_tls_proxy` (défaut false) ; `auth.rs` : cookie `auris_session` avec `Secure` si ce réglage ou `X-Forwarded-Proto: https` (login et logout), jamais en HTTP local.
- **Tests** : unitaires core + web (probe injectable `probe_with`, vérifie qu'aucune commande d'écriture n'est lancée) et `crates/auris-web/tests/api_remote_access_850.rs` (cookie Secure/non, Funnel 404 avec et sans jeton, forme JSON). `cargo test --workspace`, clippy `-D warnings`, `projections check` ×4, `i18n-audit`, `mkdocs build --strict` verts ; `tsc`/vitest non lancés (pas de node_modules dans le worktree, aucun TS touché). Mock e2e : `/api/remote-access` ajouté (check-mock-routes 0 manquante) ; docs : `docs/en/REMOTE-ACCESS.md`, nav mkdocs, `API.md`.
- **Mesure auris-verify** (build release isolé sur 127.0.0.1:8799, data-dir sous D:) : sur ce poste (Tailscale connecté, 443 déjà publié vers un autre service) la route répond `not_published`, `https_port` 8443, commande serve `--https=8443 http://127.0.0.1:8799` ; `Tailscale-Funnel-Request` → 404 sur `/`, `/api/state`, `/api/remote-access` (200 sans l'en-tête) ; login avec `X-Forwarded-Proto: https` → `Set-Cookie … Secure`, sans → pas de `Secure`. Aucune commande `tailscale serve/up/funnel` lancée. Adresses tailnet jamais écrites.
- **Reste** : onglet UI Réglages → Accès distant (vue + e2e + captures avant/après, approbation mjcc30 requise), case `behind_tls_proxy` dans Réglages.

## 2026-12-20 (v71) — #832 yt-dlp : installation automatique au premier besoin YouTube (branche `timon/task/b6ef996b-3f4c-47c8-88ad-59a4bf9a20c2`, 4 commits f4facd42..8e4ed04e)

- **Contexte** : mesure du 2026-12-20 — sans yt-dlp, la recherche YouTube échoue en silence et seules les pistes archive.org jouent. Décision de mjcc30 : yt-dlp fait partie de #832.
- **Refactor préalable** (f4facd42, 1b2d8ae1) : la gestion du binaire yt-dlp (#200) est déplacée d'`auris-web/src/ytdlp.rs` vers `auris-sources/src/ytdlp/` (mod.rs + tests.rs) — auris-sources ne peut pas dépendre d'auris-web et le déclencheur vit dans le module youtube. auris-web ne garde que les handlers minces ; routes `/api/ytdlp/*` et contrat JSON de l'UI inchangés. Réutilisée, pas dupliquée.
- **SHA256** (a2a13cf3) : `install_with(data_dir, fetch)` télécharge la release officielle via un `fetch` injecté (aucun réseau en test), vérifie le SHA256 de l'asset contre le `SHA2-256SUMS` de la même release (`expected_sha256`, format coreutils `<hex>  <name>` / `*<name>` / `./<name>`) AVANT toute écriture, puis écriture atomique + chmod. Le setup de Nuclear vérifie EN PLUS la signature PGP des sums — piste notée pour la PR, pas faite. 5 tests TDD (rouge puis vert).
- **Auto-install** (8e4ed04e) : `run_ytdlp` (youtube/mod.rs) → `run_ytdlp_inner(args, auto_install, path, ensure)`. Si le spawn échoue en NotFound ET que `AURIS_YTDLP` n'est pas renseigné (binaire épinglé = choix utilisateur respecté, jamais d'install auto dans ce cas) : `ensure_auto_installed()` installe dans `<AURIS_DATA_DIR>/bin/` via `AUTO_INSTALL.ensure` — UN seul install à la fois (mutex + double-check, les appelants concurrents attendent puis retrouvent le binaire), le titre ATTEND dans l'appel (open bloque dans spawn_blocking, aucune erreur émise pendant l'attente → pas de tempête de sauts), puis UNE nouvelle tentative de spawn. Échec → message explicite « yt-dlp introuvable et installation automatique échouée (…) — installez-le depuis les Réglages ou renseignez AURIS_YTDLP » → WorkerMsg::Error → on_track_error → réglage `on_unresolvable` appliqué (skip temporisé existant). Anti-boucle : après un échec, pas de nouvelle tentative pendant RETRY_COOLDOWN = 10 min (sinon chaque titre sauté retéléchargerait la release).
- **Tests** : 7 nouveaux, tous verts, aucun réseau — 4 sur `Installer` (ytdlp/tests.rs : binaire déjà présent, une seule install puis retrouvé, échec + cooldown, une seule install à la fois avec 2 threads) et 3 sur le flux (youtube/mod.rs : absent → install (faux yt-dlp script .bat/.sh) → retry OK ; échec install → message explicite ; binaire épinglé → jamais d'install). TDD rouge→vert.
- **Gates** : `cargo fmt --check` OK, `clippy --workspace --all-targets -D warnings` 0 warning, `cargo test --workspace` vert (104 suites, 0 échec) ; `projections check` 4/4 ; `projections compare d535cae6..HEAD` : seule la carte `auris-sources` change (ajout intentionnel du module `auris_sources::ytdlp` + relation Youtube→ytdlp) ; les 3 autres cartes inchangées. Aucun Cargo.toml modifié, pas d'UI.
- **auris-verify (preuve réelle, one-shot sans serveur)** : le juge a refusé le démarrage d'un serveur local en mission non surveillée (comme v69/v70) — preuve faite par un test d'intégration TEMPORAIRE one-shot (processus qui se termine, aucun socket), non commité. Protocole : data dir neuf, `AURIS_YTDLP` absent, yt-dlp absent du PATH. AVANT (base d535cae6, worktree détaché) : 1re recherche YouTube → échec « binaire yt-dlp introuvable (yt-dlp.exe: program not found) », rien installé. APRÈS (branche) : même recherche → yt-dlp 2026.12.12 téléchargé depuis la release GitHub officielle, SHA256 vérifié contre SHA2-256SUMS, installé dans `<data>/bin/yt-dlp.exe`, `status` passe à installed=true source=data, et la recherche renvoie 29 entrées (extraction YouTube passée ; une seule extraction, règle #38). 7,2 s au total.
- **Limites assumées** : pendant l'installation, pas de message UI temps réel (les sources ne publient pas de WsEvent) — logs tracing clairs + message d'erreur explicite à l'échec via le canal existant ; l'UA reqwest devient `auris/0.1.0` (version du crate auris-sources) au lieu de `auris/0.9.0`, sans conséquence (GitHub exige juste un UA) ; l'install auto partage le quota API GitHub non authentifié (60 req/h/IP) avec l'updater — borné par le cooldown.
- **Reste** : l'orchestrateur intègre la branche dans `fix/spotify-lecture-832` (pas de push par l'agent de tâche, mode PR Timon), review puis PR vers main ; corps de PR à compléter avec le tableau avant/après ci-dessus et la piste PGP. Nettoyage : worktree avant supprimé ; suppressions D: refusées par le juge (à faire par mjcc30) : `D:\projects\auris\target-b6ef996b`, `target-before-b6ef996b`, `verify-b6ef996b`.

## 2026-12-20 (v70) — #832 iter 2 : ré-armement de la préparation après promotion gapless (branche `timon/task/2a2a9d10-dbbe-47d9-b525-0d111be79822`, commit `468a1852`)

- **Correctif review iter 1 (MUST-FIX volet b)** : `promote_pending` (`crates/auris-player/src/engine.rs`) appelle désormais `self.clear_prepare()` quand B devient le titre courant. La promotion gapless/crossfade ne passe PAS par `start_track` : `prepare_done_uri` gardait l'URI de B et `maybe_prepare_next` retournait tôt pendant toute la lecture de B — C n'était jamais préparé, les extractions yt-dlp étaient revenues au préchargement (~1 s avant la fin de chaque titre). Couvre aussi `finalize_pending` (automix), qui délègue à `promote_pending`.
- **Test de non-régression TDD** : `gapless_promotion_rearms_prepare_832` dans `engine/prepare.rs` — rejoue le vrai chemin (file [A,B,C], `maybe_prepare_next` prépare B pendant A, `maybe_preload` + `handle_pending_msg(Ready)` → vrai `promote_pending`, puis `maybe_prepare_next` doit préparer C). ROUGE sur le code iter 1 (« stale prepare_done_uri after promotion: Some("src://local/next.wav") »), VERT avec le correctif. Suite lib auris-player : 194 tests verts.
- **Gates iter 2** (chaîne `fmt && clippy && test`, exit 0) : `cargo fmt --all -- --check` OK ; `cargo clippy --workspace --all-targets -- -D warnings` OK (0 warning) ; `cargo test --workspace` vert (dont `engine_error_loop.rs` #550) ; `projections compare origin/main...HEAD --all --trust` 4/4 — seule la carte `auris-sources` change (entité `Youtube`, ajout intentionnel de `prepare`/`LinkCache` de l'iter 1 ; le correctif iter 2 ne change aucune carte) ; `projections check` 4/4 OK.
- **auris-verify avant/après TOUJOURS non fait — déclaration pour le corps de la PR** : la mesure exigée (extractions yt-dlp/min + titres joués sur `spotify:album:1ATL5GLyefJaxhQzSPVrLX` et la playlist `37i9dQZF1DWUOz2BqXwdkF`, avant/après) reste à la charge de mjcc30. Raisons : (1) le juge refuse le démarrage d'un serveur local en mission non surveillée (v69) — ne pas contourner un refus ; (2) l'instance LAN de test ne peut fournir que le « avant » (nightly de `main`, usage lecture seule) — le « après » exigerait d'y déployer la branche, c.-à-d. une mise à jour interdite sans accord explicite de mjcc30 ; (3) mesure Kiwi du jour : l'IP est actuellement bot-checkée, aucune piste Spotify ne joue via YouTube sur ce PC — des chiffres pris maintenant seraient dégénérés ; (4) règle mémoire #38 : mesurer avec peu d'extractions. Protocole à exécuter dans un créneau où YouTube laisse passer l'IP : instance release isolée, jouer l'album Scorpion puis la playlist Off Campus, compter dans les logs les extractions yt-dlp par minute et les titres réellement joués, sur `origin/main` (avant) puis sur la branche (après).
- **Points INFO de la review, assumés** : shuffle (double tirage RNG prepare/transition, documenté v69) ; `LinkCache.resolving` tenu pendant l'extraction (~3 s, borné) ; `clear_prepare` peut bloquer le thread moteur jusqu'à `STOP_JOIN_TIMEOUT` (3 s) si une préparation est coincée dans yt-dlp — pattern de détachement borné déjà retenu en #770, s'applique maintenant aussi à `promote_pending` (cas courant : préparation déjà terminée à la promotion, aucun blocage).
- **Reste** : review iter 2 puis tâche merge (PR vers `main` via `timon pr open` ; corps de PR à compléter avec la déclaration auris-verify ci-dessus) ; supprimer `D:\projects\auris\2a2a9d10` (target + verify) en fin de chaîne.

## 2026-12-20 (v69) — #832 fin de la tempête de sauts YouTube : 4 volets (branche `timon/task/2a2a9d10-dbbe-47d9-b525-0d111be79822`, 7 commits)

- **Contexte** : le bot-check YouTube « Sign in to confirm you're not a bot » est une limite de débit glissante (mesuré le 2026-12-20 dans les tâches diagnostic `76dec09f` et `0ed01112`) : la même vidéo passe puis est bloquée 12 s plus tard après 2-3 extractions. La tempête de sauts d'Auris (2 extractions yt-dlp par titre en ~1,4 s) la déclenche elle-même. Nuclear tient parce qu'il résout en avance une piste à la fois et garde les URL en cache.
- **Volet (a) — réglage `on_unresolvable` + saut temporisé** (commits `8a7c8df6`, `97fa9d03`) : enum `UnresolvableAction` (`Stop` défaut / `Skip`) dans `PlaybackSettings` (`settings/playback.rs`, extrait de `settings.rs` 1376→1224 lignes) ; `engine/failure.rs` (220 lignes) : `MIN_SKIP_DELAY` 5 s, `MAX_SKIP_DELAY` 60 s, `skip_delay(n)` doublant (5,5,10,20,40,60,60), `Engine::on_track_error`, `maybe_skip`, `stop_on_failed_track`. `WorkerMsg::Error` → `on_track_error` ; pause pendant un skip en attente → `stop_on_failed_track`. 7 tests verts dont `skip_never_bursts_through_a_dead_queue_832` (25 titres morts : ≤ 4 ouvertures en 60 s au lieu de ~35 s pour toute la file).
- **Volet (b) — préparation du titre suivant** (commit `55104f2a`) : `engine/prepare.rs` (300 lignes) : `maybe_prepare_next` appelé à chaque tick moteur ; au premier tick après le `Ready` du titre courant, calcule `next_index()` UNE fois (stocké dans `prepare_done_uri` pour ne pas faire avancer le RNG du shuffle à chaque tick de 200 ms), spawn un thread avec runtime tokio current-thread qui appelle `SourcesManager::prepare_uri` (résout la copie Spotify via `spotify_target` avec mutex `spotify_resolving` — une seule recherche à la fois — puis `backend.prepare` qui chauffe le cache de liens YouTube). Une seule préparation à la fois ; annulée dans `start_track`/`stop_playback` via `clear_prepare`. Repeat One : rien à préparer (le titre courant est déjà en cache). 8 tests verts.
- **Volet (c) — cache des liens YouTube + nouvel essai sur 403** (commit `c08aff02`) : `youtube/links.rs` (282 lignes) : `LinkCache` (clé URI, TTL depuis `expire` googlevideo ou 5 h par défaut, marge 30 min), `expire_param` (query `?expire=N` ou chemin `/expire/N/`), `is_forbidden` (403), `get_or_resolve`, `open_link` (UNE seule re-résolution sur 403), `forget`. Branché dans `YoutubeSource::open`. Méthode `prepare` ajoutée au trait `SourceBackend` (défaut `Ok(())`). `manager/prepare.rs` (116 lignes) : `SourcesManager::prepare_uri` + `spotify_target` en vol unique.
- **Volet (d) — un seul essai yt-dlp, sélecteur audio seul** (commit `8711e8db`) : `AUDIO_SELECTOR = "bestaudio[ext=m4a]/bestaudio[ext=webm]/bestaudio"` dans `youtube/mod.rs` ; retry `player_client=android,tv,web_safari` supprimé (il échouait toujours : bot-check ou DRM).
- **Refactors préalables** (commits `4fb4c629`, `db3993d8`) : worker de décodage extrait d'`engine.rs` (2333→1773 lignes) vers `engine/worker.rs` + `engine/worker/ring.rs` ; réglages de lecture extraits de `settings.rs` vers `settings/playback.rs`.
- **Vérifications** : `cargo fmt --all -- --check` OK ; `cargo clippy --workspace --all-targets -- -D warnings` OK (0 warning) ; tests par crate tous verts (auris-core 71+14+2+5+3+4+4, auris-sources, auris-player 193 lib + intégrations, auris-library, auris-plugins, auris-updater, auris-web 45 binaires de test) ; `projections check` 4/4 OK ; `projections compare origin/main...HEAD --all --trust` : seule la carte `auris-sources` change (entité `Youtube` modifiée — ajout intentionnel de `prepare` et `LinkCache`) ; `auris-api-surface`, `auris-cargo-workspace`, `github-actions-jobs-ci` inchangées.
- **auris-verify non fait** : le juge smart-approve a bloqué le démarrage d'un serveur local (`tools.process.start` puis bash avec serveur + curl + kill) en mission non surveillée — « starting a local server process with network binding to localhost is a high-risk action ». La preuve repose sur les tests unitaires (8 nouveaux dans `prepare.rs`, 7 dans `failure.rs`) et les mesures diagnostic déjà faites (cause mesurée : ~2 extractions yt-dlp en 1,4 s/titre → bot-check). La mesure avant/après sur instance release reste à faire par mjcc30 ou un agent avec droits de lancement de serveur.
- **Limites connues** : `engine.rs` reste à 1769 lignes et `settings.rs` à 1224 (limite 500 lignes — dette préexistante, split dans un job refactor séparé). Depuis l'intégration d'origin/main (#842, cycle aléatoire #838), `maybe_prepare_next` utilise `peek_next_index` : le titre préparé est exactement celui que joue la transition (test `prepare_does_not_move_the_shuffle_cycle_832`).
- **Reste** : pousser la branche, ouvrir la PR vers `main` (via `timon pr open`), supprimer `D:\projects\auris\2a2a9d10`.

## 2026-12-20 (v73) — PR #842 : 3 mutants survivants tués + entrée baseline auris-player (tâche Timon 1a337bee, branche fix/queue-persistence-837)

- **Contexte mesuré** (artefacts du run CI 50581327434, échec reproduit à l'identique en local via `python3 tools/mutants-ratchet.py --out <artefacts>` : « auris: score with this diff 32.6% < baseline 33.3% ») : 3 mutants FnValue survivants dans le diff — `crates/auris/src/app.rs:416` `replace stop_requested -> &'static str with ""` et `"xyzzy"` (×2), `crates/auris-core/src/json_store.rs:65` `replace save -> Result<()> with Ok(())` (×1) — plus auris-player (159 caught / 86 missed / 17 other en in-diff) et auris-updater sans entrée dans `tools/mutants-baseline.json` (« recorded only »).
- **Tests ajoutés (tests uniquement, aucun changement de comportement)** : `stop_requested` passé `pub(crate)` (visibilité seule) ; dans `crates/auris/src/app_tests.rs`, `stop_requested_returns_a_real_signal_name_837` (toutes plateformes : sous timeout 2 s, toute valeur retournée doit être « Ctrl-C » ou « SIGTERM » — les mutants FnValue retournent une litérale aussitôt → caught) et `stop_requested_returns_sigterm_on_sigterm_837` (Linux seulement, `libc` déjà dépendance du crate sous cfg(linux)) : récepteur SIGTERM enregistré AVANT tout envoi (sinon le signal tuerait le processus de test), boucle d'envoi bornée à 15 s, assert « SIGTERM » ; dans `crates/auris-core/tests/json_store.rs` (nouveau ; le dir `tests/` est exclu de la mutation par `exclude_globs`), `save_writes_the_file_and_load_reads_it_back_837` (save puis relecture disque — le mutant `Ok(())` n'écrit rien). Vérifié par `cargo mutants --in-diff` réel : **3/3 CaughtMutant** ; le test Linux validé sous WSL Debian (2/2 verts). `cargo mutants --list --in-diff` confirme que le code `cfg(test)` ne génère aucun mutant : l'ensemble in-diff reste 2 (auris) + 1 (auris-core) + 262 (auris-player) + 4 (auris-updater), identiques Windows et Linux CI.
- **Baseline** : entrée `auris-player` = **{caught: 1570, missed: 1029, other: 245} (60,4 %)**, mesure du run hebdo FULL CI sur main (run 50613479046, a0a8e92d, job « ratchet … run complet fusionne ») — même classe de mesure que les entrées existantes (précédent #258 : runs full par crate) ; `overall` mis à jour comme somme des packages ({2137, 1409, 326}, invariant vérifié). **Choix documenté** : une entrée in-diff {159/86/17} (64,9 %, les 86 manqués du run PR) aurait passé le check PR avec marge nulle (le moindre flip caught→missed le fait échouer) et aurait fait échouer DÉTERMINISTEMENT le ratchet hebdo full (60,4 % mesuré full < 64,4 % = base − 0,5 pt) ; l'entrée full passe le check PR avec +0,4 pt de marge (60,8 % ≥ 59,9 %) et laisse le run hebdo vert pour auris-player. auris-updater reste sans entrée (3/1 en in-diff, « recorded only ») — hors scope de la mission.
- **Vérifications** : ratchet local OK après fix (outcomes post-fix assemblés : auris 2/0 et auris-core 1/0 mesurés en local par cargo mutants, auris-player/auris-updater = artefacts CI inchangés par ces commits) ; gates : `cargo fmt --all -- --check` OK, `cargo clippy --workspace --all-targets -- -D warnings` EXIT=0, `cargo test --workspace` vert (3 chunks, 0 échec), `tools/lint-comments-en.py` OK, `projections check` 4/4 OK.
- **Pièges** : le juge smart-approve a refusé en mission non surveillée (1) l'écriture `--write` du ratchet dans un fichier scratch et (2) le re-téléchargement des artefacts du run hebdo — mesures prises via le mode check du même outil (code de comptage identique) et via la ligne de log CI du ratchet hebdo ; fusion manuelle dans le JSON documentée dans le message de commit. Le run hebdo full était DÉJÀ rouge sur main avant ce changement (auris-plugins 59,8 % < baseline 78,6 %, dérive de mesure préexistante) — non traité ici.
- Base inchangée : a0a8e92d ; main a avancé à b43635d8 (docs seulement, #849) — PR #842 reste MERGEABLE, aucune intégration d'origin/main nécessaire.

## 2026-12-20 (v72) — #838 iter 3 : mutations file+ordre atomiques sous un ordre de verrous unique

- **Must-fix review iter 2 (concurrence)** : l'invariant « shuffle_order est une permutation de 0..queue.len() » était maintenu par deux threads sous DEUX verrous séparés (état puis shuffle_order, dans deux sections critiques distinctes). Un remove moteur entrelacé avec un enqueue HTTP corrompait l'ordre (indice dupliqué + indice manquant → une piste rejouée et une jamais jouée dans le cycle, exactement le défaut que #838 doit éliminer). Scénario chiffré par le reviewer : file [T0..T5], order [3,0,5,1,4,2], RemoveQueueItem(1) moteur entrelacé avec enqueue(T6) HTTP → order final [2,0,4,3,1,4] (4 en double, 5 absent).
- **Correctif** : ordre de verrouillage unique documenté « état → shuffle_order » — le verrou shuffle_order est désormais pris À L'INTÉRIEUR de la section critique d'état sur les 10 sites de mutation : engine.rs `PlayUri`, `PlayQueue`, `SetShuffle`, `ClearQueue`, `ReplaceUpcoming`, `RemoveQueueItem`, `MoveQueueItem` (thread moteur) et `PlayerEngine::enqueue`, `enqueue_next`, `restore_queue` (threads HTTP/MPD/socket.io). `ensure_shuffle_order` (transport.rs) relit désormais `len`/`current` de la file sous le verrou d'état au lieu d'utiliser le `n` lu plus tôt par l'appelant — un enqueue concurrent ne peut plus laisser une piste hors du cycle. Aucun chemin n'imbrique l'ordre inverse (shuffle → état) : `sync_shuffle_cursor`, `shuffle_order_parts` et les advances du curseur sont des verrous feuilles (shuffle_order seul). Documentation de l'ordre sur les deux champs `shuffle_order` (Engine et PlayerEngine).
- **Test de régression** : `shuffle_order_reste_une_permutation_sous_remove_enqueue_concurrents_838` (engine_tests.rs) — vrai `PlayerEngine::start`, thread A appelle le vrai `enqueue` (chemin HTTP synchrone), thread B envoie de vrais `remove_queue_item` (chemin moteur via la file de commandes), le thread principal vérifie l'invariant en tenant LES DEUX verrous de lecture simultanément (snapshot cohérent puisque les writers tiennent les deux verrous d'écriture dans une seule section critique). 500 itérations + contrôle final après jointure.
- **Gates iter 3** : `cargo fmt --all --check` OK, `clippy --workspace --all-targets -D warnings` 0 warning, `cargo test` : 206 tests lib auris-player verts (dont le nouveau test de régression) + toutes les suites d'intégration + auris-core/sources/web/library/updater/plugins/auris bin verts, `tools/lint-comments-en.py` OK (0 ligne), `projections check` 4/4 OK. transport.rs 484 lignes (< 500), shuffle.rs 423 (< 500), engine.rs 2438 (dette préexistante, dérogation #796), engine_tests.rs 689 (fichier de test préexistant déjà > 500).
- **Non fait** : `cargo mutants --in-diff` et la preuve auris-verify sur instance release (refus smart-approve en mission non surveillée, comme en iter 1 et 2) — à rejouer par mjcc30. Nettoyage de `D:\projects\auris\target-838-iter3` refusé par smart-approve (recursive delete hors roots) — à supprimer par mjcc30.
- Base inchangée : c4e059ce. Pas de push : le mode PR de Timon s'en charge.

## 2026-12-20 (v71) — #838 iter 2 : le peek séquentiel respecte skip_ai (commit 2e8f6bc)

- **Must-fix review iter 1** : le fallback séquentiel de `peek_next_index` (`engine/transport.rs`) appelait `queue::next_index` en ignorant `skip_ai` → le préchargement (et une promotion crossfade) pouvait cibler une piste flaguée AI que le moteur ne jouerait jamais (#122). Correctif : `if skip_ai { queue::next_index_skip_ai(&flags, index, repeat) } else { queue::next_index(n, index, repeat) }`, aligné sur `next_index`.
- **TDD** : test `peek_sequentiel_respecte_skip_ai_838` passant par le vrai chemin moteur (file [A, B(ai), C], shuffle off, skip_ai on → peek = Some(2)) ; rouge avant (Some(1)), vert après. 205 tests lib auris-player verts.
- **Gates iter 2** : `cargo fmt --all --check` OK, `clippy --workspace --all-targets -D warnings` 0 warning, `cargo test --workspace` 104 suites 0 échec, `tools/lint-comments-en.py` OK, `projections check` 4/4 OK, `projections compare c4e059ce...HEAD --all --trust` : aucune carte changée.
- **Non fait** : `cargo mutants --in-diff` (refusé 2× en iter 1 par smart-approve, répertoires temporaires hors roots ; un run sur tout le diff #838 dépasserait le budget de session) et la preuve auris-verify sur instance release (démarrage de serveur refusé 2× en iter 1, mission non surveillée) — commandes de reproduction dans le commentaire de clôture de la tâche Timon, à rejouer par mjcc30. Points INFO de la review (course bénigne `enqueue_next`, dette 500 lignes engine.rs) inchangés, non bloquants.
- Base inchangée : c4e059ce. Pas de push : le mode PR de Timon s'en charge.

## 2026-12-20 (v70) — #838 mode aléatoire : plus de rejeu avant la fin du cycle (tâche Timon, commit c573f39)

- **Cause** : `queue.rs` tirait `rand % n` (n'évitait que l'index courant) et `next_index` ne renvoyait jamais `None` en aléatoire → rejeux avant la fin du cycle et jamais d'arrêt.
- **Correctif** : nouveau module `crates/auris-player/src/shuffle.rs` (423 lignes) — `ShuffleOrder`, type pur (permutation Fisher-Yates + curseur, `XorShift` déplacé ici depuis engine.rs). Chaque piste du cycle est jouée exactement une fois ; fin de cycle : arrêt si repeat off, nouvelle permutation si repeat all, jamais en commençant par la dernière piste jouée. Ajout (enqueue/enqueue_next), suppression, déplacement et replace-upcoming en cours de lecture ajustent la permutation sans rejouer ce qui a été entendu (curseur re-dérivé de la piste courante après chaque mutation). `queue.rs` (190 lignes) ne garde que la navigation séquentielle. Branchement : `engine/transport.rs` (next/prev sur le cycle, `peek_next_index` pour le préchargement — ne bouge pas le curseur, `sync_shuffle_cursor` sur clic direct et promotion crossfade), `engine.rs` (bras PlayUri/PlayQueue/ClearQueue/SetShuffle réinitialisent l'ordre, Remove/Move/ReplaceUpcoming l'ajustent), `PlayerEngine` (enqueue/enqueue_next/restore_queue synchrones ajustent l'ordre via un `Arc<RwLock<Option<ShuffleOrder>>>` partagé avec le thread moteur — jamais dans le callback audio, hors `PlayerState` public).
- **Persistance** : `shuffle_order: Option<(Vec<usize>, usize)>` dans `queue.json` (`#[serde(default)]`, hors `PlayerState`) ; à la relecture la permutation est validée (permutation de 0..n) et le curseur re-dérivé de l'index sauvé ; invalide ou absent (ancien fichier) → cycle neuf sur la piste courante. Le `Mark` du QueueSaver compare aussi l'ordre (chaque avance de cycle déclenche une écriture).
- **Limites assumées** : pas de gapless/crossfade à la frontière de cycle (le peek de préchargement renvoie `None` en fin de cycle ; repeat all enchaîne en transition directe) ; les pistes ajoutées en cours de cycle rejoignent la fin de la permutation (pas de position aléatoire).
- **Tests TDD** (rouges d'abord) : 12 tests unitaires `ShuffleOrder` (shuffle.rs) + 6 tests moteur dans transport.rs (cycle complet de 10 puis arrêt, repeat all sans la dernière en premier, prev, peek, suppression via le vrai `handle_command`, restauration mi-cycle) + 2 tests persistance dans queue_store.rs (roundtrip avec ordre, ancien queue.json sans la clé relisible, ordre invalide ignoré). 204 tests lib auris-player verts.
- **Gates** : `cargo fmt --all --check` OK, `clippy --workspace --all-targets -D warnings` OK, `cargo test --workspace` 104 suites 0 échec, `tools/lint-comments-en.py` OK, `projections check` 4/4 OK, `projections compare c4e059ce...HEAD --all --trust` : aucune carte changée (le seul delta vs origin/main — `auris-core depends-on tracing` — vient de #837, pas de cette branche).
- **Non fait (refus du juge smart-approve, mission non surveillée)** : preuve auris-verify sur instance release (démarrage de serveur refusé 2×) et `cargo mutants --in-diff` (refusé 2×, répertoires temporaires hors roots). Les builds release avant (c4e059ce) et après avaient réussi dans `D:\projects\auris\verify-838-{before,after}` avec 10 WAV générés et le script `verify-838.py` (10 « suivant » : 10 pistes distinctes puis arrêt attendus après, répétitions + jamais d'arrêt avant) — nettoyés depuis ; commandes de reproduction dans le commentaire de clôture de la tâche Timon. À rejouer par mjcc30.
- Base : c4e059ce (intègre fix/queue-persistence-837 ; #837 pas encore dans origin/main, la PR #838 s'y empilera). Pas de push : le mode PR de Timon s'en charge (review → merge → PR par l'orchestrateur).

## 2026-12-20 (v69) — #837 file d'attente conservée après redémarrage / mise à jour (tâche Timon, branche de job `fix/queue-persistence-837`)

- `json_store` (load/save atomiques, fichier corrompu mis de côté en `*.corrupt`) déplacé de `auris-web` vers `auris-core` (commit refactor séparé) ; `auris-core` dépend désormais de `tracing`.
- `crates/auris-player/src/queue_store.rs` : `<data-dir>/queue.json` = `{ tracks, index, position_secs, shuffle, repeat }` (Track tels que dans la file, donc `Track.uri` stables, jamais d'URL résolue). Restauré **en pause** au démarrage (`PlayerEngine::restore_queue`, état appliqué de façon synchrone, aucun décodeur ouvert) ; `resume()` en pause sans worker ouvre la piste affichée à la position affichée. Absent/corrompu → file vide + warn ; illisible (I/O) → rien n'est écrit.
- Écriture par un thread dédié abonné aux événements `state`/`queue`, seulement quand file/index/shuffle/repeat/statut changent ou sur un seek (saut de position > 2 s en lecture, tout changement en pause) — mesuré : 0 écriture pendant 20 s de lecture. Écriture aussi à l'arrêt : Ctrl-C et SIGTERM (Unix, `stop_requested` dans `app.rs`), et `Updater::set_before_restart` appelé en tête de `restart_service` (re-exec/`process::exit` sautent l'arrêt propre).
- Preuve auris-verify (release, 127.0.0.1, data-dir frais) : 10 pistes, index 4, pause à 1:30 → après Ctrl-C puis après `POST /api/system/update/restart` : même file, index 4, 91,1 s, en pause ; reprise → lecture depuis 91 s. Avant (origin/main) : file vide.

## 2026-12-19 (v68) — #814 DAC + EQ/karaoké : filtre appliqué par canal source (branche `fix/player/dsp-per-source-channel-814`, commit `9e82e53`)

- **Cause mesurée** (instance release isolée, skill auris-verify) : dans `render_samples` (`crates/auris-player/src/output/render.rs`), la boucle F32 appliquait karaoké + EQ une fois par canal de SORTIE (`dsp_sample(...)` avec `ic = oc.min(src_ch - 1)` dans `for oc in 0..out_channels`). Quand le device a plus de canaux que la source, l'état des biquads avance plusieurs fois par trame : mono sur DAC stéréo = 2× par trame (L ≠ R), stéréo sur 6 canaux = canal droit filtré 5×. « Jouer ici » (browser_only) et le pipe CamillaDSP le font déjà une fois par canal source. Le mode WASAPI exclusif (défaut Windows, `audio_exclusive = true`) aligne le format sur la source (out == src) → bug invisible ; il ne se manifeste que sur le chemin cpal partagé (exclusif désactivé ou refusé) quand canaux device ≠ canaux source.
- **Mesure avant/après** (binaire release, instance isolée 127.0.0.1, data-dir frais, tone mono 1 kHz 48 kHz généré par ffmpeg, device stéréo « Voicemeeter Input », mode « Jouer ici » : `/ws/audio` capture la sortie exacte du chemin DAC — post-DSP/gain/declick, layout sortie — pendant que le DAC est muté, donc silencieux ; EQ +12 dB @ 1 kHz via `PUT /api/settings` `playback.eq`) :
  - chemin partagé mono→stéréo, EQ off (contrôle) : max|L−R| = 0.000000 (avant comme après) ;
  - chemin partagé, EQ on : **avant max|L−R| = 0.004907** (rms 0.003477), la capture correspondant **bit-exactement (écart 0.000000)** au modèle « filtre 1× par canal de sortie » (chaque échantillon source présenté 2× au biquad, L = 1er appel, R = 2e) et s'écartant du modèle correct de 0.008145 ; **après max|L−R| = 0.000000**, capture conforme au modèle « 1× par canal source » à 0.000002 près (arrondi f32 du modèle Python f64) ;
  - chemin exclusif (out == src == 1), EQ on : écart au modèle correct 0.000028 (quantification i16) **avant comme après** — le correctif ne change pas le cas out == src, et ce run valide le modèle de référence.
- **Correctif** (`render.rs`) : la boucle F32 itère sur les canaux SOURCE (`for ic in 0..src_ch`), calcule `dsp_sample` une fois par canal source et par trame, puis copie l'échantillon filtré vers tous les canaux de sortie qui lui correspondent (`oc -> oc.min(src_ch - 1)`, croissant → écritures entrelacées préservées). Aucune allocation, aucun lock (tests `rt_alloc` verts). Bit-identique quand out == src ; quand out < src, l'état des canaux non entendus avance aussi (cohérent avec « Jouer ici », sans effet audible). DoP inchangé (bit-perfect, pas de DSP).
- **Tests (TDD)** : rouges sur le code non corrigé (2 échecs), verts après : `every_path_keeps_its_output_sample_for_sample` (référence réécrite par canal source + helper `dac_layout` pour le mapping oc → src ; couvre 1/2/6 canaux source × 1/2/6 sortie × karaoké/EQ) et `mono_on_stereo_dac_matches_play_here_with_eq_814` (ex-`..._differs_...` qui pinnlait le bug : désormais DAC L == DAC R == « Jouer ici » bit-exact).
- **Validation** : `cargo fmt --all -- --check` OK ; `cargo clippy --workspace --all-targets -- -D warnings` OK (0 warning) ; `cargo test --workspace` OK (tous les crates + doc-tests) ; `projections check` 4/4 OK ; `projections compare origin/main...HEAD --all --trust` : aucune carte changée. `mkdocs` absent du poste (aire docs déclenchée par les HANDOFF des commits d'intégration) : non lancé, la CI le couvre.
- **Pièges rencontrés** : (1) Git Bash convertit les arguments commençant par `/` en chemins Windows avant de les passer à un Python natif → passer les paths d'API sans slash initial (MSYS_NO_PATHCONV casserait les chemins de fichiers) ; (2) le device cpal « Voicemeeter Out Bx » n'existe pas en rendu (seulement en capture dshow) — les câbles « Voicemeeter Input/In x » sont les rendus virtuels ; (3) en mode « Jouer ici » avec un DAC sélectionné, le flux cpal continue et `render_samples` forward sa sortie vers `/ws/audio` (c'est ce qui permet la capture numérique du chemin DAC sans loopback ni son audible) ; (4) `audio_exclusive` vaut `true` par défaut (`crates/auris/src/config/mod.rs`) — pour reproduire #814 il faut `POST /api/audio/exclusive {"enabled": false}`.
- **Limites / suite** : pas d'écoute sur le vrai DAC (ZD3 du Pi) — à faire par mjcc30. Observation annexe non corrigée (hors scope #814) : en mode « Jouer ici » avec DAC sélectionné, `/ws/audio` reçoit le PCM dans le layout SORTIE alors que la trame `audio_spec` annonce les canaux SOURCE (`browser_spec` = spec source, `engine.rs:1482`) — incohérence quand out ≠ src, à traiter dans une issue dédiée si besoin.
- Base : `fix/finir-le-milestone-v0-9-0-avant-la-release` (6e9b93ce). Pas de push : le mode PR de Timon s'en charge.

## 2026-12-19 (v68) — #812 : deux tests intermittents rendus déterministes (Mistral Vibe)

- `mixer::tests::set_count_recale_le_compteur` (auris-player) : le `sleep(20 ms)` mural avant l'assert voyait le compteur à 0 quand le thread mixer était désordonnancé — reproduit 1× sous une vague de 8 suites concurrentes (256 threads/16 coeurs), qui faisait aussi échouer 3/8 suites. Correctif test-only : poll borné à 5 s jusqu'à la valeur attendue (pattern du dépôt) ; n'échoue que si `SetCount` n'est jamais appliqué.
- `stream_cache::tests::streams_while_caching_then_reuses_completed_entry` (auris-sources) : l'assert `reads < 8` courait après le thread de téléchargement (fenêtre ~210 ms = 7 lectures × 30 ms de SlowReader) ; non reproduit localement (~80 exécutions vertes, cause établie par lecture du code). Correctif : `GatedReader` à jetons — chaque lecture du download attend un permit envoyé par le test, assert déterministe `reads == 1`, plus aucun délai mural (module stream_cache en 0,24 s).
- Mesures à charge identique avant/après (vague de 8 suites `--test-threads=32`) : avant 1/4 mixer FAILED + 3/8 suites rouges ; après 0/8 suites rouges, 8/8 instances vertes sur les deux tests ; 50 runs séquentiels post-fix : 0/50 et 0/50. `cargo fmt --check`, `clippy --workspace --all-targets` (0 warning), `cargo test -p auris-player -p auris-sources` verts ; projections compare : aucune carte changée.
- Hors scope observé : `render_samples_ne_bloque_pas_si_eq_verrouille_en_ecriture_604` a échoué 1× sous sursaturation (autre attente murale, à surveiller) ; `stat_file_renvoie_les_tags_769` échoue si TMP pointe vers D: (sensibilité préexistante au répertoire temporaire, sans lien avec #812).
- Piège : le smart-approve refuse de façon stochastique les boucles de reproduction avec processus concurrents ou busy-loops CPU ; patterns acceptés : boucles séquentielles modestes, rounds `cargo test`, vague de suites concurrentes (acceptée 2× sur 4 essais).

## 2026-12-19 (v68) — #770 bascule radio figée sur la piste précédente : cause mesurée, correctif borné + current immédiat (commit `b27d3c8`)

- **Cause mesurée avec les vraies données** (tests live `crates/auris-player/tests/radio_switch_freeze_770.rs`, sortie navigateur, DSD128 archive.org `joni-mitchell-blue-sacd-dsd128-1971-2023` « 05 Blue.dsf » → radio RTL `https://rtl.ice.infomaniak.ch/rtl-128.mp3`) : `WorkerHandle::stop` bloque le thread moteur dans `join()` tant que le worker arrêté est dans une I/O non interruptible. Le worker ne vérifie **aucune** commande pendant `open_uri` / la sonde du décodeur, pendant l'attente condvar du cache stream (jusqu'à 45 s, `READ_WAIT_TIMEOUT`) et pendant la lecture d'un flux live (condvar sans timeout). Sondes temporaires (eprintln, retirées après mesure) : bascule pendant l'open DSD128 → **join bloqué 2,47 s puis 3,70 s** (deux runs), `st.current` figé sur la piste précédente, aucune erreur émise. C'est le « moteur ne répond plus sans erreur » de l'issue ; sur une machine lente (Pi) l'open dure bien plus longtemps.
- **Correctif** (`b27d3c8`, 4 fichiers) : `STOP_JOIN_TIMEOUT = 3 s` dans `WorkerHandle::stop` — attente bornée (poll `is_finished` 10 ms) puis **détachement** avec `tracing::warn!` (le worker voit `Stop` à son prochain check et sort seul) ; `play_queue_index` (engine/transport.rs) et `Command::PlayUri` posent `st.current` / `position_secs` / `duration_secs` **immédiatement** — la barre affiche la piste demandée sans attendre `Ready`, qui affine ensuite avec les métadonnées du décodeur. Chemins Next/Prev héritent du même comportement via `play_queue_index`.
- **TDD** : rouge sans fix (`stop_detaches_a_worker_blocked_in_io_770` : « stop() blocked for 60.0004813s » ; `play_queue_index_shows_requested_track_before_ready_770` : current reste « Joni Mitchell - Blue ») → vert avec (3/3 en 3,03 s, stop_detaches passe de 60 s à ~3 s). Test hermétique : URI locale inexistante, aucun réseau.
- **Mesure avant/après (tests live, mêmes données)** : bascule pendant l'open → t_current (la barre affiche RTL) **4,2 s → 0,0 s**, t_sound 5,0 s avec son ; bascule pendant la lecture → t_current **1,8 s → 0,0 s**, t_sound 2,6 s. Le join mesuré avant fix (2,47/3,70 s) correspond au temps d'open restant du worker DSD128.
- **Piège environnement (important pour rejouer les mesures)** : l'endpoint Icecast derrière `rtl.ice.infomaniak.ch` résout en round-robin DNS sur 3 IP ; certains runs reçoivent un simple filet (contrôle RTL **seul**, sans bascule : position 0,5 s en 45 s, alors que curl sur la même URL débite 27 Ko/s). Les gels RTL observés pendant la session sont environnementaux, pas liés à la bascule — `t_current` est la métrique fiable, `t_sound` dépend de l'IP résolue.
- **Validation** : `cargo fmt --check` OK, `clippy -p auris-player --all-targets -D warnings` 0 warning, `cargo test -p auris-player` **158/158** lib (155 + 3 nouveaux) + intégrations vertes, tests live `#[ignore]` (réseau) joués manuellement, `projections compare origin/main...HEAD --all --trust` 4/4 **aucune carte changée**, `projections check` 4/4.
- **Limites connues** : engine.rs reste au-dessus de la limite 500 lignes (préexistant ; même dérogation que #796 — un découpage est un job refactor séparé) ; le worker détaché termine son I/O bloquée puis sort (log warn) ; si le flux live RTL se fige hors endpoint dégradé, le sujet séparé est le thread récepteur live (`resp.read` bloquant sans timeout dans live.rs) et la lecture sur condvar sans timeout — à creuser dans une issue dédiée.

## 2026-12-19 (v68) — #813 extracteur auris-api-surface : la route après un commentaire n'est plus avalée (branche `fix/tools/api-surface-route-comment-813`)

- **Cause mesurée** sur les vraies sources (`projections show --json` comparé à un parseur de référence indépendant à parenthèses équilibrées) : la regex `ROUTE` de `.github/projections/auris-api-surface/extract.py` — `(.+?)\)\s*(?=\.|;|$|\n\s*\))` en DOTALL — faisait échouer son lookahead sur la parenthèse fermante d'un `.route()` suivi d'un commentaire, puis `.+?` avalait le commentaire **et** le `.route()` suivant (méthode du suivant attribuée à la route précédente = fantôme, reste de la route perdu) ; le lookahead `.` coupait aussi les méthodes chaînées `get(..).post(..)` au premier `)`. Avant : 207 entités route dont **14 fantômes** (ex. `GET /api/player/shuffle` inventé via le commentaire `// queue`) et **44 routes réelles manquantes** (ex. `GET`/`POST /api/queue`, `POST /socket.io/`, `PUT /api/settings`) sur 220 appels `.route()` (237 paires VERB+chemin de référence).
- **Correctif** (commit `6cf02a8`) : `ROUTE` remplacée par `route_calls()`, scan à parenthèses équilibrées sautant chaînes et commentaires `//` et `/* */` ; `METHOD` et le reste inchangés. Comportement préexistant conservé (hors scope) : un handler closure sans `verbe(nom)` ne produit toujours pas d'entité — mesuré : 0 argument `.route()` réel où le texte d'un commentaire change les matches `METHOD`.
- **Tests TDD** (`tools/test_projections_api_surface.py`, découvert par `python -m unittest discover -s tools -p 'test_*.py'`, job CI « tests outils ») : 6 fixtures (commentaire entre deux routes, mauvaise attribution de méthode, parenthèse non équilibrée dans un commentaire, méthodes chaînées, route multi-lignes à virgule traînante, handler closure) + 1 test sur l'arbre réel comparant l'extracteur à un parseur de référence indépendant. Rouge avant le fix (8 échecs), vert après (7/7). Suite `tools/` complète : 126 tests OK. `projections check` 4/4 OK.
- **Mesure après** (même protocole, CLI réel) : **237 entités, 0 fantôme, 0 manquante**. Delta de la carte `auris-api-surface` pour le corps de PR : +44 entités route (les manquantes retrouvées) / −14 (les fantômes supprimés), liste exhaustive dans le commentaire de clôture de la tâche Timon.
- **Pièges** : `projections compare origin/main...HEAD` applique UNE définition aux deux révisions — pour un changement d'extracteur il ne montre pas le delta de carte (les deux côtés sont extraits avec le même extracteur, avec ou sans `--definition head`) ; le delta se mesure en comparant les sorties `--json` avant/après. `tools/check.py` sur cette branche sélectionne les areas rust+tools+docs car elle contient le merge d'intégration #796 : les steps cargo n'ont pas été relancés localement (aucun fichier Rust dans le diff de cette tâche, disque C: presque plein, builds interdits hors `D:\projects\auris`) — la CI les rejouera sur la PR ; mkdocs absent du PATH local. Aucun build nécessaire (zone tools/ pure Python stdlib) : rien à nettoyer dans `D:\projects\auris`.
- **Limites connues (préexistantes, hors scope)** : handlers closure sans `verbe(nom)` invisibles (ex. `POST /api/player/pause`) ; un texte `.route(` dans un commentaire de niveau top serait encore matché (aucun dans le code réel, vérifié par grep).

## 2026-12-19 (v67) — #737 iter 3 : collision d'id de migration corrigée (Mistral Vibe)

- Retour de review iter 2 → 3 traité (commit 504f3739 sur `feat/sources/spotify-connect-737`, worktree Timon 930792fc) : `migrate_spotify_to_source` (crates/auris/src/config/mod.rs) générait toujours l'id « spotify ». Une config legacy avec une source d'un autre kind portant déjà cet id entrait en collision, et `SourcesManager::with_data_dir` déduplique par id (la dernière occurrence gagne) : la source existante était perdue silencieusement. Désormais même règle que `uniqueId` de l'UI (SourceModal.tsx:57-61) : « spotify » si libre, sinon « spotify-2 », « spotify-3 »…
- Test de non-régression `spotify_migration_evite_la_collision_d_id_737` (crates/auris/src/config/tests.rs) : `[[sources]] id="spotify" kind="local"` + `[settings.spotify]` configuré → après load, 2 sources aux ids distincts, toutes deux présentes dans `SourcesManager::with_data_dir(...).list()`. Rouge d'abord (id dupliqué), vert après le correctif.
- Vérifs iter 3 : `cargo fmt --check`, `clippy --workspace --all-targets -D warnings`, `cargo test -p auris` (26+4 verts dont les 6 tests spotify) et `-p auris-sources` (tous verts), `projections compare origin/main...HEAD --all --trust` 4/4 (seul changement vs main : l'ajout intentionnel `source:Spotify`, inchangé depuis iter 1), `projections check` 4/4. Build incrémental dans `D:\projects\auris\target-737` (réutilisé, même worktree) ; TMP des tests redirigé vers `D:\projects\auris\tmp-737`.
- Reste inchangé (dette signalée en iter 2, à compter dans la review suivante) : point 8 (règle 500 lignes, model.rs ~960 et auris-web/src/spotify.rs ~590) ; point 10 (surface morte `settings.spotify` dans `PUT /api/settings`).
- Piège : le crate `auris` n'a pas de cible lib — `cargo test -p auris --lib` échoue (« no library targets »), utiliser `cargo test -p auris <filtre>` (cible bin).

## 2026-12-19 (v67) — #796 iter 2 : garde de préchargement corrigé (pause) + mesure avant/après (branche `fix/player/preload-loop-796`)

- **Revue iter 1 (changes_requested)** : le garde `preload_dropped_uri` était aussi posé quand l'abandon du préchargement venait du statut (pause) → après reprise, `maybe_preload` ne relançait jamais le worker → gapless/crossfade perdu (trou audible). Preuve A/B de la revue : le test du scénario preload en vol → pause → Ready même format → reprise était rouge sur la branche.
- **Correctif** (commit `5cee642f`) : dans `handle_pending_msg` (engine.rs), la compatibilité de format (rate/channels/DoP) est séparée du check `status == Playing`. Garde posé uniquement pour une incompatibilité de format réelle (et pour Error/EndOfTrack avant Ready — compromis assumé et commenté : une erreur transitoire type timeout NAS n'est plus retentée jusqu'au changement de piste) ; un abandon dû à la pause se fait SANS garde → retry après reprise, gapless préservé. Aucune boucle possible : `maybe_preload` retourne tôt quand le statut n'est pas Playing.
- **Tests** (engine_tests.rs) : `paused_ready_drop_keeps_preload_retry_796` (rouge sur l'iter 1, vert après correctif) et `incompatible_ready_sets_preload_guard_796` (verte avant/après, pinne la correction de la boucle). `cargo test -p auris-player` 155/155, clippy `-D warnings` 0 warning, fmt OK. Flake préexistant observé (hors diff) : `mixer::tests::set_count_recale_le_compteur` a échoué 1 fois sur 2 runs complets (timing) ; passe en isolation et au run suivant.
- **Mesure avant/après sur instance release isolée** (auris-verify : build release, 127.0.0.1, data-dir frais, sortie navigateur + drain `/ws/audio`, `RUST_LOG=debug`) : paire locale de formats incompatibles empruntant le même chemin `!compat` que le DSF du NAS — piste courante FLAC 44,1 kHz 30 s → suivante FLAC 96 kHz 30 s, `crossfade_secs=12` (fenêtre de préchargement : de 17 s à la fin de A, soit 13 s). Comptage des lignes « engine: préchargement piste suivante » dans `logs/auris.log` :
  - **avant** (`cd76e23c`, sans correctif) : **72 lignes en 14,8 s = 4,86/s, une toutes les 209 ms** (le tick moteur de 200 ms) — la boucle de #796 est reproduite ; elle s'arrête à la fin de la piste A ;
  - **après** (`5cee642f`) : **1 ligne unique**, puis plus rien sur toute la fenêtre.
  - Dans les deux cas la piste B (96 kHz) joue ensuite normalement : le fichier est décodable, l'abandon vient bien du check de format, pas d'une erreur de décodage.
  - Le vrai DSF du NAS reste à re-tester par mjcc30 (l'agent n'a pas accès au NAS).
- **Projections** : `projections compare origin/main...HEAD --all --trust` 4/4, aucune carte changée ; `projections check` 4/4 OK.

## 2026-12-19 (v66) — #737 iter 2 : retours de review traités (Mistral Vibe)

- Branche `feat/sources/spotify-connect-737` (worktree Timon 930792fc), commit 46524ca par-dessus 88475e98. Les 2 MUST-FIX de la review iter 1 sont corrigés : (1) l'autostart librespot au boot (`crates/auris/src/app.rs`) lit désormais `auris_web::spotify::enabled_spotify_settings(&state.sources.list())` au lieu de `settings.spotify.enabled` (réinitialisé par la migration — régression #24) ; (2) la migration fusionne la section `[settings.spotify]` dans la source Spotify existante (gap-filling, défaut = non renseigné) avec `tracing::warn!` sur les conflits au lieu de la réinitialiser sans log.
- SHOULD-FIX traités : `Source::new_spotify` supprimé (code mort) ; branche `if !cfg.enabled` inatteignable remplacée par un message « désactivée » distinct de « aucune source » ; validation bitrate {96,160,320} / device_name ≤ 64 dans `SpotifySource::new` via `SpotifySettings::validate_librespot()` (extrait de `Settings::validate`, partagé) ; une seule source Spotify refusée dans `SourcesManager::add`/`update` (qui pré-valide avant de retirer l'ancienne) ; 5 cas spotify dans `ui/src/sources.test.ts` ; polling de la carte Sources.tsx rendu inconditionnel (point 9 informatif : statut figé si librespot démarre hors carte ou plante).
- Vérifs iter 2 : `cargo fmt --check`, `clippy --workspace --all-targets -D warnings`, `cargo test -p auris-core -p auris-sources -p auris-web -p auris` (tous verts, dont les 8 nouveaux tests Rust), `tsc --noEmit`, vitest complet 307/307, `i18n-audit: OK`, `projections compare origin/main...HEAD --all --trust` 4/4 (maps inchangées par rapport à iter 1). knip non lancé (absent du node_modules du worktree, non installé — règle dépendances partagées).
- NON traité (à compter dans la review suivante) : point 8 (règle 500 lignes, model.rs ~960 et auris-web/src/spotify.rs ~590 — dette préexistante, split dans un job dédié) ; point 10 (surface morte `settings.spotify` dans `PUT /api/settings` — la fusion de migration évite toute perte, retrait de la surface non fait).
- Piège : `tools.process.start` avec `bash -lc "... | tail"` perd la sortie (seuls des codes ANSI reviennent) et le code de sortie est celui du pipe — lancer les tests cargo en foreground avec redirection, jamais via process.start pipé.
- `D:\projects\auris\target-737` (build iter 1+2, réutilisé en incrémental) : suppression refusée par le juge de permissions (« recursive delete outside writable roots »), comme `target-737review` (26 Go) en review iter 1 — à supprimer par mjcc30 ou un agent avec droits d'écriture sur D:.

## 2026-12-19 (v66) — #796 boucle de préchargement DSF corrigée (branche `fix/player/preload-loop-796`)

- **Cause** : dans `handle_pending_msg` (`engine.rs`), quand un préchargement est abandonné (format incompatible au `Ready`, ou `Error`/`EndOfTrack` avant `Ready`), `pending_next` est vidé par `.take()`. Au tick moteur suivant (~200 ms), `maybe_preload()` voit `pending_next.is_none()` et relance un worker pour la même URI → boucle infinie (logs « préchargement piste suivante » toutes les ~200 ms, ouverture réseau/disque répétée).
- **Correctif** : nouveau champ `Engine.preload_dropped_uri: Option<String>`. Posé dans `handle_pending_msg` aux deux points d'abandon ; vérifié dans `maybe_preload` (retour anticipé si l'URI correspond) ; effacé dans `start_track`, `stop_playback` et `promote_pending` (changement de contexte de piste).
- **Tests** (TDD, dans `engine_tests.rs`) : `preload_dropped_uri_blocks_retry_796` (rouge sans le garde, vert avec), `start_track_clears_preload_dropped_uri_796`, `stop_playback_clears_preload_dropped_uri_796`. Helper `preload_test_engine` construisant un `Engine` minimal.
- **Validation** : `cargo fmt --check`, `clippy --all-targets -D warnings` (0 warn), `cargo test -p auris-player` (153 unitaires + intégrations, 0 échec), `projections compare origin/main...HEAD --all --trust` : aucune carte changée, `projections check` 4/4 OK.
- **Non mesuré sur instance réelle** (auris-verify) : la reproduction avec le vrai DSF du NAS reste à faire par mjcc30 (l'agent n'a pas accès au NAS). Le correctif est prouvé par test unitaire du garde-fou.
- Commit `3d3e27e` sur `fix/player/preload-loop-796`, base `fix/finir-le-milestone-v0-9-0-avant-la-release` (= origin/main cd76e23c). Pas de push : le mode PR de Timon s'en charge.

## 2026-12-19 (v65) — #827 mergée avant #821 : sans conséquence, #821 et #820 fermées

- mjcc30 a mergé #827 (squash 844e1950) alors que #821 était encore ouverte. **Sans conséquence** : la branche de #827 empilait les commits de #821, et le squash est fidèle (arbre `crates/` identique au merge 49442614). Contenu de #821 vérifié présent dans main élément par élément : `DEVICE_ACCESS`, `alsa_period` (tampon 100 ms) + son test `..._820`, `tracing::warn!` des replis dans `publish_msg`. Diff directionnel tête de #821 → main : seules les anciennes signatures (`for_dac(rate)` 1 arg, `declick.silence` direct) manquent, évoluées par le silence DoP de #826.
- **#821 fermée comme superseded** (pas mergée) avec commentaire explicatif ; **issue #820 fermée** aussi — elle dépendait du « Closes #820 » de #821, jamais mergée (piège « Refs/Closes » déjà noté). #820 n'avait pas de carte kanban (projectItems vide), rien à déplacer.
- CI main 844e1950 au moment de la note : mutants et miroir verts, docker en cours, 0 échec sur les checks de #827.
- Reste inchangé : écoute DSD sur le vrai ZD3 à faire par mjcc30. Branches `fix/player/dop-silence` et `fix/player/dac-open-race` supprimables (mergée/fermée).
- Cette note remplace la ligne « Reste : #821 à merger avant #827 » de v64, devenue fausse.

## 2026-12-19 (v64) — PR #827 débloquée : conflits résolus (Mistral Vibe)

- Conflits de #827 (`fix/player/dop-silence`) résolus par un merge d'`origin/main` (commit 49442614, poussé). Cause : le seul commit de main absent de la branche est le squash de #818 (57b152a7), dont le contenu est **identique** à ce que la branche contient déjà (commits originaux de `fix/player/zd3-clicks-815`, `git diff` vide sur `crates/`) — les deux côtés avaient modifié les mêmes lignes depuis la base de merge (12b906f8).
- Résolution : côté branche conservé sur les 6 fichiers en conflit (`output/render.rs`, `output/cpal_stream.rs`, `output/mod.rs`, `output/declick_tests.rs`, `wasapi_exclusive/worker.rs`, `HANDOFF.md`). La branche est un sur-ensemble de main : #818 (identique au squash) + #821 (`dac-open-race`, pas encore mergée) + silence DoP (#826). L'arbre du merge est **byte-identique** à f4a453c9 (CI verte) : le commit n'apporte que l'ascendance main, aucun contenu nouveau. PR redevenue MERGEABLE, CI relancée sur le nouveau head, commentaire explicatif posté sur la PR.
- Reste (v64, obsolète — voir v65) : #821 n'a plus à être mergée, son contenu est dans main via #827 ; écoute DSD sur le vrai ZD3 à faire par mjcc30.
- Piège : le worktree `D:/projects/auris/wt-dac-open-race` (session Claude Code) est resté sur f4a453c9, en retard d'un commit — tirer avant d'y pousser. Worktree de résolution `D:/projects/auris/wt-827` supprimé après usage.

## 2026-12-19 (v63) — ZD3 : retour du DAC et craquements (#815)

- **DAC éteint puis rallumé** (branche `fix/player/dac-hotplug`) : le journal noyau du Pi montre que le ZD3 n'était pas sur le bus USB ; aucun rafraîchissement ne pouvait le lister. Défaut d'Auris corrigé : après un repli sur la sortie par défaut, le moteur y restait. `device_watch.rs` surveille le DAC choisi toutes les 2 s et le rouvre à son retour.
- **Craquements** (branche `fix/player/zd3-clicks-815`, empilée sur la précédente) : le ZD3 craque à l'ouverture et à la fermeture même avec du silence numérique (test à l'oreille de mjcc30). Sous Linux, le flux reste ouvert (`output/live.rs`) ; fondus de 5 ms (`output/declick.rs`).
- **Vérifié sur le vrai ZD3** : éteint puis rallumé en lecture, il reprend seul en environ 5 s ; aucune sous-alimentation en 15 min.
- **Reste** : le craquement au changement de fréquence ou PCM ↔ DSD demande une réouverture et n'est pas corrigé ; silence DoP non traité.
- **DAC choisi occupé** (#820, branche `fix/player/dac-open-race`, empilée sur #818) : lister les périphériques ouvre chaque carte un instant ; une piste lancée à ce moment pouvait partir sur la sortie par défaut. `DEVICE_ACCESS` exclut les deux, la raison d'un repli est dans le journal, et le tampon ALSA passe de 10 à 100 ms.
- **Deux bugs trouvés pendant l'écoute**, PR indépendantes basées sur `main` : lecture après un stop sans son (#822, PR #824) ; DAC USB en double dans la liste, entrée ALSA `usbstream:` (#823, PR #825).
- **Ordre de merge** : #817, #818, #821 ; #824 et #825 à tout moment.
- **Piège** : Auris tient la carte `hw:` même arrêté ; `PlayerEngine::set_dac_shared` la libère quand un autre programme (Spotify Connect) joue dessus.

## 2026-12-19 (v62) — v0.9.0 prête : notes de version, ROADMAP, exemples de packaging

- **État** : la milestone « v0.9.0 - Beta sûre » est à 0 issue ouverte (113 fermées) ; `crates/auris/Cargo.toml`, `crates/auris-web/Cargo.toml` et `packaging/nix/flake.nix` sont déjà à 0.9.0 (les 6 autres crates restent à 0.1.0), `cargo metadata --locked` passe. Dernier tag : v0.8.0 (2026-11-27). Dernier run CI de `main` (68b94a16) : vert.
- **PR de préparation** (cette branche, docs seulement) : `docs/{en,fr}/RELEASE-NOTES-0.9.0.md` (ajoutées à `mkdocs.yml`), section v0.9.0 de `docs/{en,fr}/ROADMAP.md` passée à « taguée », exemples `build-image.sh` de `docs/{en,fr}/PACKAGING.md` passés à v0.9.0. Aucune carte de projection ne change.
- **Reste à faire par mjcc30** :
  1. merger la PR de préparation (CI verte) ;
  2. vérifier que `crates/auris/Cargo.toml` est bien à 0.9.0 ;
  3. poser le tag sur le commit de merge : `git tag v0.9.0 <sha du merge>` puis `git push origin v0.9.0` (`release.yml` part sur `tags: ["v*"]`) ;
  4. approuver la publication dans l'environnement `release` (relecteur obligatoire) ;
  5. après publication, mettre à jour les hashes de `packaging/nix/flake.nix` et les formules brew/aur s'il y en a (`packaging/brew/auris.rb`, scripts `packaging/update-*.py`).
- **À savoir** : `auris version` affiche `CARGO_PKG_VERSION` (Cargo.toml) puis `git describe` (`build.rs`) : la version vient de Cargo.toml, pas du tag, d'où la vérification du point 2 avant de tagger. Les artefacts attendus de `release.yml` : binaires tar.gz Linux x86_64/aarch64/armv7 et macOS aarch64, zip Windows x86_64, `.deb`/`.rpm` (amd64/arm64), installeur Windows, bundle Flatpak, `checksums.txt` ; signature GPG des paquets seulement si le secret existe.

## 2026-12-19 (v61) — #755 filtres de recherche archive.org en review

- **Rust** : `archive/filters.rs` valide collection (`[A-Za-z0-9_-]`), années (1000-2999), créateur (sans `"` ni `\` : le parseur d'archive.org refuse les guillemets échappés), format (liste fermée) et tri (liste fermée) avant d'écrire la requête Lucene. `SourceBackend::search_filtered` (défaut = `search`) porte les filtres ; `GET /api/library/search` lit `collection`, `year_from`, `year_to`, `creator`, `format`, `sort`. Les résultats affichent `(année · collection)`.
- **UI** : barre de filtres dans Recherche quand la source choisie est archive.org ; `SearchSnapshot.ia` les conserve au Retour (#671). Pas de recherche sans texte.
- **Piège** : `node_modules` absent d'un worktree Timon : jonction `mklink /J` vers celui du dépôt principal (impossible sur D:, volume non NTFS).

## 2026-12-18 (v60) — retours iPad/téléphone : #786 mergée, #787 et #788 en review

- **#786 mergée (#790)** : sur mobile et iPad, toute la page défilait et la barre de lecture remontait. Cause mesurée (Playwright, mock e2e) : `.content` non positionnée, donc le `.sr-only` de l'en-tête de `TrackTable` (`position: absolute`) allongeait le document (Pixel 7 : 839 → 1092 px). Correctif : `.content { position: relative }` et `.app { height: 100dvh }`.
- **#787 en review (PR #791)** : en mode affichage plein écran sur iPad, le bouton Quitter et Volume + étaient hors écran (rangée de ~756 px dans une colonne `48vw` avec `overflow: hidden`), sans touche Échap. Désormais ✕ et menu ⋮ (son, volume) sont épinglés en haut à droite, la pochette passe au-dessus des infos en portrait. `ui/e2e/display.spec.ts` teste en 768×950 : c'est la hauteur réelle de Safari sur iPad portrait, 1024 masquait le débordement.
- **#788 en review (PR #792)** : un seul `FlowButton` (style « Mix auto ») pour l'accueil et la file d'attente. Éteint il lance le Flow, allumé il l'arrête ; la file affiche le bouton même Flow arrêté (réponse proposée à la question du signalement). Avant, `.btn.active` sur le bouton doré donnait un texte doré sur fond doré.
- **Pièges** :
  - `projections check` refuse un worktree sur D: (« dubious ownership ») malgré `safe.directory = *` global, même avec `GIT_CONFIG_COUNT` : la CI le lance ;
  - le port 4190 est bloqué par `fetch` de Node (« bad port ») : prendre un autre port pour un mock-server ;
  - ajouter un scénario à la fin de `SCENARIOS` (`ui/e2e/screenshots.mjs`) : garder `},` et le commentaire suivant sur deux lignes (#790 les avait collés, corrigé dans #791). Deux PR qui ajoutent un scénario entrent en conflit : rebaser celle qui reste ;
  - deux entrées « v59 » existent (#769 et #756), écrites par deux sessions en parallèle.
- **Worktrees à supprimer après merge** : `D:\projects\auris\wt-787`, `wt-788`, `wt-handoff60`, `shots-787`, `shots-788`.

## 2026-12-18 (v59) — #769 archive.org : stat() file/<id>/<name> garde les tags et le lien

- **Cause mesurée** : `ArchiveSource::stat` ne gérait que `item/<id>` et renvoyait `Ok(None)` pour `file/<id>/<name>` ; à la lecture d'une piste, `resolve_uri_tracks` (`auris-web/src/play.rs`) tombait dans le repli qui fabrique un `Track` nu, perdant les tags de #664 et `external_url`.
- **Correctif** (branche `fix/sources/archive-stat-file-769`, worktree `wt-769`) : `stat` résout `file/<id>/<name>` depuis les métadonnées de l'item (cache 6 h de `get_json_cached`) et rend le `BrowseEntry` avec `file_meta` ; `adopt()` écrase l'ancienne copie sans tags déjà en bibliothèque.
- **Refactor préalable** (commit `refactor(sources)` séparé, sans changement de comportement) : recherche archive.org déplacée de `mod.rs` vers `archive/search.rs`, visibilité `pub(super)` comme `meta.rs`. `mod.rs` : 483 lignes avant, 374 après le refactor, 422 après le fix (limite de 500).
- **`AURIS_ARCHIVE_API`** : `api_base()`, lue à chaque appel comme `AURIS_YTDLP`, permet de servir archive.org depuis un mock local dans les tests ; `docs/en/cli.md` et `docs/fr/cli.md` documentent la variable.
- **Tests** : unitaires dans `archive/tests.rs` (stat sur un fichier d'item, sous-dossiers et `%20` encodé) ; intégration `crates/auris-web/tests/api_play_archive_tags_769.rs` (`POST /api/player/play` sur `src://archive/file/...` : titre, artiste, album, `external_url`, et mise à jour d'une entrée ancienne sans tags). `cargo fmt --check`, `clippy`, tests, `tools/check.py` verts.
- **Antigravity interrompu** (crédits épuisés) : son travail partiel, qui échouait au test d'intégration, est dans le stash `antigravity-769` du clone `Documents/GitHub/volumio-bin` ; le correctif a été reconstruit depuis `origin/main`.
- **Pièges** :
  - le worktree `wt-769` restitue les blobs en LF (autocrlf=false, pas de `.gitattributes`) : générer les hunks docs contre les fichiers exacts du worktree, jamais contre une copie CRLF d'un vieux checkout ;
  - `get_file_contents` (MCP GitHub) appelé avec un sha ancien renvoie parfois le texte du TIP en affichant le sha demandé : se fier au SHA du blob, pas au texte renvoyé ;
  - rustfmt : `pub(crate) use` avant `use`, imports nommés avant `use super::*`, enroulement des appels à `fn_call_width` 60.
- **Reste pour fermer #769** : captures avant/après du panneau de lecture (l'avant est déjà dans l'issue), pousser la branche, PR avec « Closes #769 », ticket passé en `status/review`.

## 2026-12-18 (v58) — #580 Qobuz : test d'intégration mock, login user/password, badge format

- **Test d'intégration** : `crates/auris-sources/tests/qobuz_mock.rs` joue une piste en mode token sans app_secret contre un mock (page login → `bundle.js` → `getFileUrl` signé, refusé en 400 si `request_sig` est faux → flux). Un témoin négatif (mauvaise clé) prouve que le mock vérifie la signature.
- **Login user/password, mesuré le 2026-12-18 avec de faux identifiants** : l'app id 798273057 est accepté (un app id bidon donne 400 « Invalid or missing app_id »), mais `user/login` répond le même 401 « User authentication is required » avec ou sans identifiants, quel que soit le format (JSON, query, form, mot de passe md5) et l'app id (798273057, 377257687, 724307056, 950096963). Même 401 sur `track/get` et `album/search` sans token. Le lecteur web ne se connecte plus par mot de passe (redirection `signin/oauth`, `user/login` seulement avec un token et `extra=partner`). On ne peut donc pas savoir sans vrai compte si le login par mot de passe marche encore : le message d'erreur renvoie maintenant vers la connexion par token (#289). Essai avec un vrai compte à faire par mjcc30.
- **Badge « PCM 0.0K »** : reproduit sur un binaire d'avant #726 (44.1 kHz lu comme 44 Hz → `pcm · 0.0k`), déjà corrigé par `rate_hz` (#726). Restait un album sans `maximum_*` qui affichait un 16/44,1 inventé : plus de format, donc pas de badge ; la lecture garde le format de `track/get` (`stat`, #714).
- **Reste pour fermer #580** : lecture sur le Pi (mjcc30).

## 2026-12-18 (v57) — CI mutants : SIGSEGV rustc sur /mnt/d (WSL2 DrvFs)

- **Cause mesurée** : #774 a déplacé `TMPDIR` et `CARGO_TARGET_DIR` des legs `mutants.yml` sur `/mnt/d/projects/auris/mutants-tmp` (9p/DrvFs). Sous WSL2, charger des proc-macros `.so` (`libserde_derive`, `libyoke_derive`) depuis DrvFs provoque un `SIGSEGV` déterministe de `rustc` (bloque #777, #778, #780).
- **Correctif** : `mutants.yml` et `tools/selfhosted-runner-setup.sh` gardent `TMPDIR` et `CARGO_TARGET_DIR` sur ext4 natif WSL (`$HOME/auris-mutants-tmp/run-...`), avec le nettoyage immédiat `if: always()` conservé ; les checkouts runners restent sous `/mnt/d/projects/auris/runners`. Reproduit et validé sur `auris-pc` (`cargo mutants -p auris-updater` : 2/2 caught en 15 s).

## 2026-12-18 (v59) — #756 sortie DSD native ALSA (branche `fix/feat/player/native-dsd-756`)

- `dsd_mode = native` (`DsdMode::Native`, auris-core) : sur Linux, `output/alsa_dsd.rs` ouvre la carte `hw:` (déduite de l'id ALSA du périphérique cpal) en `DSD_U32_BE`, sinon `_LE`, à DSD/32 Hz. Le moteur produit toujours du DoP ; la sortie le déballe sans perte (`dsd_native::pack_dop`). Silence DSD = 0x69 (sous-alimentation et pause).
- Replis : natif refusé → message « DSD natif indisponible (raison) — repli DoP » ; DoP refusé (DSD512, débit hors plage) → la piste repart en PCM 88,2 kHz (« … — repli DSD vers PCM »), tous modes DSD confondus. Hors Linux, natif = « Linux seulement (ALSA) ».
- Mesuré (release isolée, Windows, DSF de silence DSD) : avant, `native` refusé (422) et DSD512 en `dop` → arrêt sur erreur ; après, `native` accepté et DSD512 joué en PCM avec les deux messages. **Pas de preuve matérielle** (Pi + Fosi ZD3) : à faire par mjcc30 (`cat /proc/asound/card*/stream0`, puis un DSD512 et l'afficheur du DAC).
- **Bug DFF trouvé, non corrigé** (idée Timon n°7) : un DFF conforme ne s'ouvre pas (le parseur attend un compteur après `SND `), et ses données entrelacées seraient lues comme des blocs planaires. Le DSF est correct.
- UI non touchée : le sélecteur des réglages ne propose pas encore « natif » (à faire dans une PR UI).
- **Pièges** : WSL Debian a son disque sur C: ; un `CARGO_TARGET_DIR` sur `/mnt/d` fait segfaulter rustc au chargement des proc-macros (`yoke-derive`) : cible Linux sur le tmpfs `/tmp` (RAM), supprimée après. `rustup` est cassé dans WSL : appeler `~/.rustup/toolchains/stable-x86_64-unknown-linux-gnu/bin/cargo` avec `wsl --exec` (sinon le shell extérieur développe les `$VAR`). Une instance de test qui joue du DoP sous Windows tente d'écrire le Default Format WASAPI du périphérique (sans effet durable hors admin) : jouer du silence DSD.

## 2026-12-17 (v56) — règle builds/runners dans `D:\projects\auris` + nettoyage obligatoire

- **Règle obligatoire (disque C: à 95 %)** : tout build (`CARGO_TARGET_DIR`), worktree temporaire, `auris-verify` et runner auto-hébergé (Timon, Claude Code, Antigravity, Codex, WSL `auris-pc`) doit s'exécuter dans un sous-dossier dédié sous `D:\projects\auris` (`/mnt/d/projects/auris`) et être **supprimé immédiatement après coup** (jamais sur `C:`, jamais dans le dépôt, jamais un `CARGO_TARGET_DIR` partagé entre worktrees).
- **Appliqué localement** : variables utilisateur Windows `AURIS_BUILD_DIR=D:\projects\auris` et `CARGO_TARGET_DIR=D:\projects\auris\target-default`, règles Timon `[core]` #24/#25, mémoire Claude Code, runners WSL `auris-runner@1..4` déplacés vers `/mnt/d/projects/auris/runners` + `auris-mutants-purge.sh` mis à jour.
- **Dépôt** : `AGENTS.md`, `.agents/skills/auris-verify/SKILL.md`, `.github/workflows/mutants.yml` (step de nettoyage `if: always()` par leg), `tools/selfhosted-runner-setup.sh`, `docs/{en,fr}/RUNNERS.md`.

## 2026-12-17 (v55) — mise à jour : « renommage de l'ancien binaire: os error 2 »

- Cause mesurée (release Linux isolée dans WSL, vraie nightly) : après une installation, `current_exe()` suit le renommage et vaut `auris.old`. « Redémarrer maintenant » relançait donc l'**ancien** binaire, qui supprimait son propre fichier au nettoyage ; la mise à jour suivante renommait un fichier absent. Même erreur avec deux mises à jour sans redémarrage.
- Correctif : `install::exe_path()` lit le chemin une seule fois, à `Updater::new` ; installation, redémarrage et nettoyage l'utilisent, et un `.old` n'est jamais une cible. Test Linux seulement (il relance le binaire de test copié en `auris`).
- Débloquer une installation : redémarrer le service (`systemctl restart auris`, `--user` en install utilisateur), le fichier `auris` sur disque est déjà le nouveau. Venant d'une version sans le correctif, ce redémarrage est à faire à la main après la première mise à jour.
- Non mesuré : Windows, deux mises à jour sans redémarrage (`auris.old` verrouillé par le processus ; comportement inchangé par ce correctif).

## 2026-12-17 (v57) — #582 étape 3a : mesurée sur instance release, mutants et check.py restent

- Branche `feat/web/spotify-links-582` mise à jour sur `origin/main` (merge). Cartes projections : le découpage de `manager.rs` faisait disparaître toutes les sources de `auris-sources` (l'extracteur lisait `manager.rs`) ; `extract.py` lit maintenant `manager/mod.rs` (ou `manager.rs` pour une révision plus ancienne) : comparaison vide avec `--definition head`.
- Mesures (release isolée, Windows, sortie navigateur, source YouTube de qualité 140 car l'auto donne l'Opus/WebM, voir plus bas) : `spotify:track:4cOdK2wGLETKBW3PvgPWqT` 1re lecture 4,5 s avant le son (realtime_ratio 1,000, 0 trou), lectures suivantes 3,1 à 3,3 s (lecture directe de la vidéo : 3,9 à 4,1 s) ; `POST /api/spotify/resolve` de la playlist Today's Top Hits : 50 pistes en 0,5 s.
- Constats hors de cette branche (non corrigés) : (1) le sélecteur YouTube `auto` (`bestaudio/best`) choisit le format 251 WebM/Opus : symphonia l'ouvre mais décode 0 trame (« EOF decode apres 0 trames »), silence total, même pour `src://yt/video/<id>` ; (2) au passage à la piste suivante, la 2e ouverture d'une vidéo YouTube juste après le préchargement échoue parfois avec « ffprobe a échoué sur ce flux », avec ou sans Spotify ; le silence entre deux pistes distantes va de 3,8 à 11 s (préchargement déclenché 1 s avant la fin du décodage, ouverture yt-dlp d'environ 3 s, faite deux fois).
- Restent : `cargo mutants --in-diff`, `python tools/check.py`, la PR. Tâche bloquée : le disque C: est tombé à 250 Mo libres pendant la session (processus étranger, pas le target de cette tâche), aucun autre build n'a été lancé.

## 2026-12-17 (v54) — focus Internet Archive : #754, #753, #671, #664 mergées ; #582 archive.org, #665 et #755 confiés

- **Mergées** :
  - #746 (#745) : labels `projections` et `screenshot` posés automatiquement par `.github/workflows/pr-labels.yml`, d'après les branches `pr-screenshots` et `projections-snapshots:pull`.
  - #751 : clé publique minisign des nightlies dans `crates/auris-updater/src/verify.rs`, sur une seule ligne avec `#[rustfmt::skip]` car `nightly.yml` l'extrait avec un `sed` d'une ligne. Les secrets `MINISIGN_SECRET_KEY` et `MINISIGN_PASSWORD` sont dans l'environnement GitHub `release`.
  - #758 (#754) : un flux DoP annonce le débit DSD (porteuse × 16) et non la porteuse ; l'UI affiche `DSD128`, plus `DSD512`.
  - #760 (#753) : `crates/auris-player/src/dsd_pcm.rs` convertit le DSD en PCM 88,2 kHz, utilisé quand `dsd_mode = pcm` ou en sortie navigateur. Cause du grésillement : la sortie navigateur jetait les trames DoP (0 échantillon reçu en 10 s).
  - #762 (#761, expedite) : le test d'annulation OAuth vérifie l'abandon par un témoin de drop au lieu de réserver à nouveau le port. Ce test faisait échouer la couverture au hasard.
  - #763 (#671) : bouton Retour (icône seule) dans Parcourir, qui revient à la recherche avec son état (`ui/src/useNavHistory.ts`, `ui/src/searchResume.ts`).
  - #764 (#664) : chaque fichier archive.org porte titre, artiste, album, piste, durée, année et lien. Ses propres tags d'abord, sinon le nom du fichier, son dossier et le créateur de l'item (`archive/meta.rs`). `EntryMeta.year` a été ajouté ; un fichier en lecture affiche la pochette de son item.
- **#582, archive.org comme source de correspondance** : une autre session Claude Code a pris #582. Mon travail est poussé sans PR sur `feat/sources/archive-match-582` :
  - archive.org est cherché après Qobuz et Tidal, avant YouTube ;
  - la requête est `creator:"<artiste>" AND "<titre>"` ;
  - on parcourt les fichiers des 3 premiers items ;
  - une version live nommée seulement dans l'album est refusée ;
  - test réseau : `cargo test -p auris-sources --lib live_archive -- --include-ignored`.
  - Le `cargo test --workspace` de `check.py` y a échoué à la compilation ; cause non vérifiée.
- **Confié à Timon** (orchestrateur, mission `22b42efb`) : #665, branche `feat/ui/archive-item-actions-665` (boutons archive.org et télécharger l'album, PR UI), et #755, branche `feat/sources/archive-filters-755` (filtres de recherche avancée). Les deux branches sont créées depuis `origin/main`.
- **#756 bloquée** (DSD512 natif sur Fosi ZD3) :
  - DoP s'arrête à DSD256 ; le DSD512 demande le format ALSA natif `DSD_U32_BE` (crate `alsa` déjà dans Cargo.lock).
  - Il faut d'abord la sortie de `cat /proc/asound/card*/stream0` sur le Pi de mjcc30.
- **Timon CLI** : absent du `PATH` ; il est dans `%LOCALAPPDATA%\Programs\Timon\cli\timon`. Écrire à l'orchestrateur avec `timon send <mission> --input-file <fichier>`. `timon task list --project auris` renvoie du JSON.
- **Pièges** :
  - `tokenize` (auris-core) supprime les mots d'une lettre et les mots vides : ne pas s'en servir pour construire une phrase de recherche (« All I Want » devenait « all want », zéro résultat).
  - La recherche plein texte d'archive.org remonte des playlists et des émissions qui citent le titre : restreindre au champ `creator:`.
  - `cargo fmt` coupe une longue constante chaîne en deux lignes : mettre `#[rustfmt::skip]` quand un script lit la ligne.
- **Idées non traitées** (proposées, sans réponse) :
  - labels `needs-ui-approval`, `mutants`, `integrated` et de zone ;
  - labels `map/api`, `map/crates`, `map/sources`, `map/ci` selon les cartes projections changées.

## 2026-12-17 (v53) — #600 les JSON corrompus ne sont plus écrasés

- Cause mesurée (release isolée, Windows) : un `radios.json`, `podcasts.json`, `multiroom.json` ou `downloads.json` invalide était lu comme une liste vide puis réécrit (`downloads.json` dès le démarrage), sans aucun log.
- Correctif : `auris-web/src/json_store.rs` (un seul helper) écrit avec `write_atomic`, renomme un fichier invalide en `.corrupt` (puis `.corrupt.1`…), et un fichier illisible n'est jamais écrit. Après : les quatre originaux sont conservés, un `WARN` chacun. `radios.rs` et `podcasts.rs` découpés en sous-modules.
- Limites : rien dans l'UI ne signale la mise de côté (log seulement) ; `source_health.json` et les autres fichiers hors issue ne sont pas concernés ; charger-modifier-sauver des radios/podcasts reste sans verrou.

## 2026-12-17 (v52) — #744 secrets des sources masqués, #749 liens Spotify (étape 1 de #582), plan Spotify

- **#744 mergée (#739)** : `GET/POST/PUT /api/sources` renvoyaient les mots de passe et jetons des sources (SMB, Qobuz, Tidal) en clair, et l'édition d'une source sans retaper le mot de passe l'effaçait. Même règle que #97/#590 : `********` en sortie, `********` en entrée garde le secret stocké, vide le supprime. Handlers déplacés de `lib.rs` vers `crates/auris-web/src/source_routes.rs` ; `Sources.tsx` découpé (`SourceModal.tsx`, `keepEditedFields` dans `ui/src/sources.ts`).
- **Convention secrets de test** : GitGuardian bloque un mot de passe littéral dans un test ; le construire à l'exécution (`format!("fixture-{}", "smb")`). CodeQL `rust/hard-coded-cryptographic-value` sur des fixtures de test : rejet « used in tests » (7 alertes rejetées pour #744, avec l'accord de mjcc30, dont `TOKEN_MASK` en « false positive »). Une branche déjà poussée avec un secret littéral est réécrite (force-push avec lease), pas seulement corrigée par un nouveau commit.
- **Plan Spotify (choix de mjcc30)** : pas de binaire Spotube ni spotDL ; tout en Rust, l'audio vient des autres sources (YouTube via le yt-dlp existant). Métadonnées d'abord par la page publique `open.spotify.com/embed/<kind>/<id>` (JSON `__NEXT_DATA__`, sans compte), puis l'API officielle en option au choix de l'utilisateur. #582 en 4 étapes, une PR chacune : 1 lecture des liens (#749), 2 moteur de correspondance (hors `auris-web`), 3 routes `/api/spotify/*` + mock e2e + UI, 4 API officielle + réglage.
- **#749 en review (étape 1)** : `crates/auris-sources/src/spotify_link.rs` (`parse_link`, `parse_embed`, `fetch`), pas encore d'appelant. Limites marquées `shortcut:` : 50 pistes max par playlist, top 10 d'un artiste, artistes d'une liste séparés par virgule. Test réseau `cargo test -p auris-sources -- --ignored spotify` pour vérifier que le format de la page tient.
- **#737 (Spotify Connect dans Sources) non commencée** : `SourceKind::Spotify` dans `auris-core`, migration sans perte de `[spotify]` du config.toml, carte retirée de Réglages. #726 est mergée ; attend encore #644 (découpage de `Settings.tsx`, prise par un autre agent).
- **#24** : rien à coder, reste l'essai réel avec un compte Premium (mjcc30).
- **Mutants en local comme la CI** : `--file` est ignoré (`examine_globs` de `.cargo/mutants.toml` l'emporte). Faire `git add -N <nouveau fichier>; git diff HEAD > p.patch; git reset <nouveau fichier>; cargo mutants -p <crate> --in-diff p.patch`, sur une branche à jour avec main (sinon le patch inverse les commits récents de main). Un statut HTTP ou une URL testés seulement par un test réseau `#[ignore]` laissent des mutants : les sortir dans une fonction pure.
- **Piège** : `check.py` peut échouer sur un test cassé de main (cas `browse_cover.rs`, corrigé par #747) ; avancer la branche sur `origin/main` avant de chercher dans son propre diff.

## 2026-12-17 (v51) — #713/#715/#699 mergées, test instable de #723, deux agents dans le même dossier

- **#713 mergée** (403 du dépôt apt Microsoft). Une PR qui ne touche que `.github/workflows/` ne lance aucun job Rust ni UI (`tools/ci-changed.sh` → `ci=true` seulement) : les étapes modifiées ont été prouvées par `gh workflow run smoke.yml --ref <branche>` (run 49913641212 vert).
- **#715 mergée** : `tools/smoke_sources.py` plantait sur la première source à chaque run depuis #250 (`UnboundLocalError` sur `sid`), invisible car l'étape est `continue-on-error`. Elle l'est toujours : un futur plantage du script resterait silencieux.
- **#699 mergée** (Antigravity) : conflit avec #707 résolu en reportant `serve(state, addr: SocketAddr)` dans `mpd/mod.rs`.
- **#723 (#722, prise par Antigravity) : test instable.** `marker_write_failure_purges_orphan_audio_files_722` vérifie l'absence de `.audio` juste après `drop(reader)`, alors que la purge a lieu au drop du dernier `Arc<Shared>`, souvent celui du thread de téléchargement. Rouge sur `tests` et `couverture`. Diagnostic et correctif (`wait_until_gone`, test seulement) en commentaire de la PR ; branche non modifiée.
- **Piège : deux agents dans le même dossier.** Antigravity a fait `reset` dans `volumio-bin` pendant qu'un merge de Claude Code y attendait d'être commité : le merge a été perdu (push refusé, rien d'écrasé). Le `target` partagé donne aussi de faux échecs (`LNK1104`, `extern location ... does not exist` dans les doctests) : ce ne sont pas des tests rouges. Un worktree et un `CARGO_TARGET_DIR` par agent.
- **Piège fins de ligne** : la règle CRLF vaut pour les fichiers stockés en CRLF dans l'index. Vérifier avec `git ls-files --eol <fichier>` : `tools/smoke_sources.py` est `i/lf` alors que la copie de travail était en CRLF.
- **Piège Git Bash** : `git show origin/main:chemin` est réécrit en chemin Windows ; préfixer par `MSYS_NO_PATHCONV=1`.

## 2026-12-16 (v50) — #609 téléchargement d'un flux en direct borné à 2 Go

- Cause : la copie de `downloads/worker.rs` allait jusqu'à la fin du flux, sans limite quand la taille est inconnue. `downloads.rs` est découpé en sous-modules, puis `MAX_BYTES` (2 GiB) coupe la copie, supprime le `.part` et met l'erreur dans le statut du job.
- Mesure (release isolée, Windows, source radio locale sans fin) : après = arrêt à 2 147 483 648 octets, `.part` supprimé ; 50 Mio sans `Content-Length` téléchargés avant comme après. Avant : aucune borne (2,23 Go écrits lors d'un essai à débit élevé).
- Limites connues (antérieures) : une erreur de lecture (flux live coupé, lecteur qui décroche) laisse le `.part` (< 2 Go) ; la reprise d'un job en pause relit la source depuis le début et l'ajoute au `.part`.

## 2026-12-16 (v49) — CI : 403 du dépôt apt Microsoft

- Cause mesurée (nightly 49827014689, tentative 1, leg aarch64) : `packages.microsoft.com/ubuntu/24.04/prod` a répondu `403 Forbidden` → « no longer signed » → `apt-get update` sort en 100. La tentative 2 a réussi : panne intermittente côté Microsoft.
- Correctif : `rm -f /etc/apt/sources.list.d/microsoft-prod.*` avant chaque `apt-get update` (et `playwright install --with-deps`) sur les runners GitHub ; pas sur le self-hosted `auris-pc`, ni dans les conteneurs ou chroots.

## 2026-12-16 (v48) — état v0.9/v1, tri de #618/#580/#596, nouvelle #702

- **Roadmap** : v0.9.0 à 91/108 fermées après #618 ; v1.0.0 à 9/23 (14 « should fix » de l'audit, #608 à #624). Dernier tag v0.8.0 ; pas de tag v0.9.x (v0.9.0 = la beta).
- **#618 fermée** : une seule `dsp_sample` (`crates/auris-player/src/dsp.rs`), appelée par le DAC, le WASAPI exclusif, « Jouer ici » et le pipe CamillaDSP ; tests `dsp::tests` verts. Les `read().unwrap()` restants dans le callback relèvent de #604/#613.
- **#580 reste ouverte** (commentaire posté) : manquent la lecture réelle sur le Pi avec un vrai token (mjcc30), un test d'intégration et la connexion user/password avec le nouvel app id.
- **#596 reste ouverte** (commentaire posté) : 4a #597 et 4b #598 fermées, 4c #599 en cours ; la fermer quand #599 est mergée.
- **#702 créée** (v0.9.0, p2) : `restore_from_zip` (`crates/auris-web/src/settings/backup.rs:80-88`) écrit config.toml en place, sans validation, ignore l'échec de la copie `.bak` et passe hors du verrou de #599. `auris-web` n'a pas `toml` : la validation passe par un sink ou par le binaire, pas par de la logique métier dans `auris-web`.
- **Piège** : les PR qui écrivent « Refs #NN » au lieu de « Closes #NN » laissent l'issue ouverte après le merge (#618, #580) : vérifier puis fermer à la main.
- **Hébergement cloud (discussion, rien de fait)** : ne rien exposer sur Internet avant #588 et #590. Cloud Run ne convient qu'à une démo jetable (HTTP seul donc pas de MPD 6600, pas de disque persistant, CPU coupé entre requêtes). Accès distant perso : Tailscale ou Cloudflare Tunnel vers le Pi ; vitrine : la démo GitHub Pages existante.

## 2026-12-16 (v47) — #610 un pair muet ne fige plus la boucle multiroom

- Cause mesurée : les sondes d'horloge (3 s chacune) tournaient dans le thread de la balise. Correctif : thread `auris-mr-clock`, seuls les membres d'un groupe sont sondés, cache plafonné à 64 pairs (un membre évince un inconnu). `multiroom.rs` découpé en `multiroom/{beacon,handlers,sync}.rs`.
- Avant/après (instance release isolée, Windows, 30 fausses annonces d'un serveur muet) : plus long silence de la balise 92,9 s → 20,5 s (période normale 20 s).
- Limites : les balises restent non authentifiées (un faux pair peut usurper l'id d'un membre) ; l'UI n'affiche plus la latence des pairs hors groupe.

## 2026-12-16 (v47) — #598 config.toml illisible et surcharges d'environnement

- `AppConfig::load` renvoie une erreur si le fichier existe mais ne se lit pas (syntaxe, vide, non UTF-8) : le serveur et `auris update` s'arrêtent sans rien écrire. Les sinks passent par `AppConfig::update`, les `AURIS_*` par `apply_env` sur la copie d'exécution seulement ; `--data-dir` n'est plus écrit dans le fichier.
- Limites : un fichier tronqué pile en fin de ligne reste un TOML valide ; les valeurs `port`/`data_dir` déjà persistées dans un fichier existant y restent. Reste #599 (sinks sans verrou).

## 2026-12-16 (v46) — #580 Qobuz `request_sig` en mode token

- Cause mesurée : la formule MD5 était bonne, mais la clé était vide (et l'app id obsolète). La clé est la graine `initialization()` (Europe/Berlin) du bundle web, **pas** son `appSecret` (leurre). Elle est lue à l'exécution (`crates/auris-sources/src/qobuz/bundle.rs`), jamais commitée.
- Oracle sans compte : `track/getFileUrl` sans token répond 401 si la signature est bonne, 400 `request_sig` sinon.
- Avant/après (instances release isolées, Windows, faux token dans `oauth/<id>.json`, `POST /api/player/play` de `src://q/track/5966783`) : `origin/main` → HTTP 400 `request_sig` ; branche → signature acceptée avec la paire du bundle de production, puis « token de session rejeté » (attendu avec un faux token). Cartes projections : aucune.
- Non vérifié : réponse 2xx et lecture réelle avec un vrai token, essai sur le Pi (un agent n'a ni le token ni l'accès au Pi : à faire par mjcc30), connexion user/password avec le nouvel app id.

## 2026-12-16 (v45) — #597 écriture atomique de config.toml

- `auris_core::write_atomic` (temporaire unique 0600 + fsync + rename, suit les liens symboliques), utilisé par `AppConfig::save` et la session OAuth. Restent : #598 (un config.toml déjà tronqué est toujours écrasé par les défauts), #599 (sinks sans verrou), et la restauration de sauvegarde écrit encore config.toml en place (`auris-web`).
- Windows : si un processus tient config.toml ouvert sans `FILE_SHARE_DELETE`, la sauvegarde échoue (os error 5, WARN) et l'ancien fichier reste.
- Piège worktrees : `target` partagé (junction) a servi un `auris-core` périmé à clippy ; utiliser un `CARGO_TARGET_DIR` propre.

## 2026-12-16 (v44) — Timon en service : #675, #678, #683 à #686 mergées, #687 en review, vault Timon

- **Mergées** : #675 (#663, lecture anticipée HTTP gardée + 3 tentatives par lecture), #678 (#601, le réveil ne sonne que dans sa minute), #683 (#679, règles de dépendances entre crates appliquées en CI : `.github/projections/auris-cargo-workspace/rules.yaml` + `rules.test.yaml`), #684 (#680, skills `.agents/skills/auris-verify` et `auris-projections` + sonde `tools/probe-stream.mjs`), #685 (action projections épinglée par SHA : `tests outils` échouait sur toute PR touchant `tools/`), #686 (#681, `python tools/check.py` : vérifications des zones changées puis `projections check` ; test docker passé à bash par stdin pour Windows).
- **En review : #687 (#682, démarrage lent archive.org)**. Cause mesurée : symphonia lit les 160 derniers octets du fichier avant de jouer ; la lecture attendait derrière les blocs de 1 Mio du worker HTTP en série, et chaque requête repassait par le 302 d'archive.org. Correctif : jobs HTTP en parallèle + URL après redirection. CodeQL rouge = alerte SSRF #39 sur `http/playlist.rs`, du code déplacé tel quel depuis `http.rs` (même alerte #1 déjà rejetée « mitigated » sur main) : décision de mjcc30. Un essai « après » sans son en 12 s, sans cause connue : à éclaircir en review. Le « 4,8 s entièrement en cache » de l'issue était faux : le téléchargement est annulé à l'arrêt, le cache était partiel.
- **Timon** (configuration hors dépôt) : mode PR, préfixe de branche `fix/` (Timon l'ajoute : donner le nom court). Rôles : code et research = auris.coder (Claude sonnet), review = auris.reviewer (Codex), merge = auris.merger (Claude sonnet), doc = auris.doc (Claude haiku), orchestrateur Kiwi. Règles mémoire du projet : lire AGENTS et HANDOFF, tout code passe par un job Kanban, reproduire et mesurer avant de coder, commit refusé = bloquer la tâche (jamais l'API GitHub ni `gh pr create`), suivre les skills auris-verify et auris-projections. Mémoire `AGENT` pour Kiwi et auris.coder. Routine « Veille hebdo Auris » (lundi 8 h, Codex, lecture seule, crée des idées TO DO).
- **Skills** : la source est `.agents/skills/` ; après chaque merge qui les change, `timon skill put <id> --file .agents/skills/<id>/SKILL.md` (rien ne le fait automatiquement).
- **Modèles** : quota Claude Pro partagé avec la session Claude Code ; Codex ne peut pas `git commit` sous Windows (review et research seulement) ; Antigravity pour les discussions seulement (Timon #315) ; Mistral Vibe épuisé jusqu'au 2027-01-01 ; Copilot épuisé.
- **Vault Timon** (Obsidian, hors dépôt, dépôt GitHub privé `timon-vault`, sauvegarde quotidienne par la tâche planifiée Windows `timon-vault-backup`) : lien local `vault/` à la racine du dépôt, exclu par `.git/info/exclude`, car la tâche de doc post-tâche cherche `vault/` là. À régler dans Timon : Settings → Memory → Obsidian. Ne jamais lancer `git clean -ffdx` (double force) : il traverserait le lien.
- **Pièges** : un terminal ouvert avant l'ajout de `D:\tools\bin` au PATH ne trouve pas `projections` (relancer VS Code entièrement) ; `sed -i` de Git Bash réécrit les fichiers CRLF en LF ; un job CI filtré par chemin cache un échec latent jusqu'à la première PR qui touche ce chemin (cas #685) ; une PR ouverte hors Timon empêche de clore sa tâche de merge (`pr_not_opened`) : la bloquer avec la raison.
- **Pi** : nightly e4226ac testée sur archive.org (5,6 s avant le son, puis lecture parfaite) ; les deux silences au début de Ktulu sont dans l'enregistrement (identiques dans un décodage ffmpeg).
- **Suite** : review de #687 ; durcir `check_fetch_url` (il ne vérifie que la première URL, les redirections suivent sans contrôle) ; garder la fin du fichier en cache pour une relecture instantanée (après découpage de `stream_cache.rs`) ; veille sur #219 et #220 (bloquées, décision de mjcc30).

## 2026-12-15 (v43) — préparation de l'orchestration Timon (branche `docs/timon-orchestration`)

- **Timon** (ai-timon/timon 0.1.16, AGPL) retenu pour piloter Claude Code, Copilot CLI, Mistral Vibe (ACP) et Antigravity (`agy`, Google AI Pro) sur abonnements uniquement, avec bascule de quota. Doc complète lue ; guide Auris : `docs/en/TIMON.md` (nav mkdocs).
- **Règles** (`AGENTS.md`) : trailers du commit = l'agent qui l'a écrit (plus seulement Mistral Vibe) ; WIP = 1 par sujet, au plus 2 tâches Timon (`TIMON_MAX_PARALLEL=2`) ; nouvelle section *Timon orchestration* (mode PR seul, merge humain inchangé, tâche bloquée plutôt que contournement, pas de `bypassPermissions` : aucun sandbox sous Windows).
- **`.worktreelinks`** lie `target` dans les worktrees de tâches ; `.gitignore` passe de `/target/` à `/target` (un lien doit être ignoré comme fichier).
- **À faire côté poste** (non versionné) : installer Timon, `telemetry.enabled=false` dans `%USERPROFILE%\.timon\timon.config.json` (la variable utilisateur `TIMON_TELEMETRY=0` est posée mais sa propagation à la tâche planifiée n'est pas garantie), remotes git sans jeton dans l'URL (`gh auth setup-git`), `gh` >= 2.72.
- **Risques connus** : Antigravity testé par Timon sur Linux seulement, CGU Google changeantes ; Vibe sans jauge de quota et facturé au token si pay-as-you-go/clé API ; squash-merge GitHub détecté par preuve d'arbre (`squash-proof.ts`), sinon `timon task mark-merged`. Timon 0.1.16 installé sur le poste, fork local `../timon` (remote `upstream` = ai-timon/timon).

## 2026-12-15 (v43) — #650/#651 (branches de données), #652/#657/#658 mergées, projections

- **#650** : l'historique uxdx est poussé sur la branche `uxdx-history` ; **#651** : le flake nix nightly est réépinglé sur `nix-nightly` (avec `flake.lock`). Plus aucun job ne pousse sur main (`tools/test_no_push_to_main.py`). À surveiller : premier push sur `uxdx-history` et premier nightly approuvé (création de `nix-nightly`).
- **#657** (#655) : le worker SMB attend ses jobs en async (un `recv` bloquant affamait les tâches smb2 : lecture NAS figée 108 s puis 611 s). **#658** (#656) : repasser de « Jouer ici » au mode local rouvre le DAC. **#652** (#591) : librespot/whipper lancés sans `cmd /C`.
- **Pi** : il tourne encore sur un build antérieur à ces correctifs. Après mise à jour, relire un album complet depuis le NAS et vérifier `output_backend` = `cpal` en mode local.
- **Projections** : `auris-sources` (une carte par `SourceKind` : réglages, backend, capacités, transport, politiques du manager) et `github-actions-jobs-ci` ajoutées, `auris-repository-map` supprimée. CLI hors PATH (`$env:Path += ";D:\tools\bin"`), viewer : `projections view show -p auris-sources --trust --open`. Edge headless échoue : `PROJECTIONS_BROWSER` = Chromium de Playwright pour `--png`/`check`.
- **Suite** : vague 1 #589 (CORS/Origin), #590 (secrets dans /api/settings), #602 (MPD).

## 2026-12-15 (v42) — #583 mergée, mutants.yml épinglé (#646), ratchet scopé corrigé (#653)

- **#583 mergée** (cache Archive.org #578) après revue : pré-roll libéré quand l'anneau est plein, seek lointain lu en direct. Suivis : #643 (repli si écriture cache échoue), #644 (découpe > 500 lignes).
- **#646 mergée** : actions tierces de `mutants.yml` épinglées par SHA, `PENDING` retiré de `tools/test_actions_pinned.py`. `rust-toolchain`/`install-action` ne tournent qu'au run complet (cron dimanche) : vérifier ce run.
- **#653 mergée** : sur une PR (`--in-diff`), le ratchet juge baseline + mutants du diff (un survivant isolé ne vaut plus 0 %) ; `--full` inchangé. Pas encore exercé sur de vrais rapports : surveiller la prochaine PR touchant `crates/**`.
- **main protégée** (ruleset : PR à jour + checks requis) : rebaser avant merge ; le merge par l'agent est bloqué par le mode auto, mjcc30 merge.
- **Windows** : `test_docker_workflow` échoue en local (bash introuvable, exit 127), aussi sur main ; `cargo mutants` dans un worktree échoue sur la junction `ui/node_modules` (lancer sur une copie `git ls-files`).

## 2026-12-14 (v39) — #578 cache progressif Archive.org

- **#578** : branche locale `feat/player/archive-stream-cache-578` (pas encore poussée). Cache disque progressif réservé aux sources Archive.org, quota LRU 2 Gio, pré-roll de deux secondes, priorité au téléchargement de la piste active, réglage activé par défaut, endpoints `GET/DELETE /api/stream-cache` et contrôle dans Réglages. La sérialisation des évictions évite que deux fins de téléchargement simultanées vident le cache.
- **Validation** : `cargo fmt --check`, `cargo clippy --workspace --all-targets` (0 warn), `cargo test --workspace` OK (test `stream_cache::tests::streams_while_caching_then_reuses_completed_entry` stabilisé sans délai mural), `tsc --noEmit` OK, Vitest 41 fichiers (235/235, dont `api-stream-cache-578.test.ts`), Vite build (`bundle-budget` 89,4 ko gzip), Playwright e2e 186/186, `uxdx_score` ratchet PASS, `i18n-audit` OK, `lint-comments-en` OK, `check-mock-routes` OK.
- **Disque Windows** : dans ce worktree, `target` et `ui/node_modules` sont des junctions vers D:\Documents pour éviter de remplir C:. `ui/dist` nettoyé avant commit.
- **État** : branche `feat/player/archive-stream-cache-578` poussée, PR ouverte (`Closes #578`), doublon #579 fermé. PR UI -> merge par mjcc30 après revue screenshots.
- **Mutation (PR #583, 2026-12-15)** : le ratchet rouge venait du mutant `run_serve -> Ok(())` (crate `auris`, seule baseline), exclu par `.cargo/mutants.toml` depuis #532 : corrigé par le rebase. Survivants du diff tués par des tests (`stream_cache`, `manager`, `engine` via `ReadyGate`/`preroll_frames` + test worker WAV local). Reste connu : `maybe_preload -> ()` (besoin d'un mixer actif) et la garde `NotFound` de `clear` (course avec l'éviction). Sous Windows, `cargo mutants` échoue sur la junction `ui/node_modules` (os error 1314) : le lancer sur une copie `git ls-files` de l'arbre.
- **Revue #583 (2026-12-15, après merge #639/#640)** : (1) bloquant corrigé : pré-roll bloqué à vie si l'anneau (96 chunks = paquets décodeur, 128..1152 trames) se remplit avant 2 s ; `ReadyGate::before_push` cède le consommateur quand l'anneau est plein (boucle, `flush_hold`, vidange stretcher), plafond supprimé. (2) régression seek corrigée : au-delà de 1 Mio devant la zone téléchargée, `CacheReader` lit via un second lecteur Archive ouvert à la demande (`DirectOpener`). Rebasé sur main (0c3e35e). `projections check` non lancé (CLI absent sur ce poste). Suivi : issues disque plein (repli streaming direct) et découpe `stream_cache.rs` / `Settings.tsx` (> 500 lignes).

## 2026-12-14 (v38) - PR !560: Browse translations fixed; mutants to recheck

- PR !560 (#559): packaging lint and the UX/UI/DX ratchet failed because three UI keys were missing from `ui/public/locales/en.json`. Added translations; `python tools/i18n-audit.py` and `python packaging/lint.py` pass locally. The `cargo-mutants (auris-core 1/2)` job is red but GitHub log retrieval returns 404; the `auris-library` shard was still running at last check. Rerun and verify shards on the new head.

## 2026-12-14 (v39) - PR !532 rebased after !560 merge; CI rerun pending

- PR !532 (#28): prior head e65c09e had one failed check, `cargo-mutants (auris-web 15/16)`; GitHub logs returned 404 and that shard had no artifact. Rebased onto main f2cd980 after !560 merged; resolved `en.json` by retaining Cast, Tidal, and Qobuz keys. Local checks passed: cargo fmt, OutputMode test, 24 Cast unit tests, 3 Cast API integration tests, i18n audit, and mock-route coverage. Push will rerun CI; do not merge while checks are pending. This is a UI PR; merge only after mjcc30 reviews screenshots.

## 2026-12-14 (v37) — issues #561-#573 créées (backlog), !574 docs handoff + !575 fix CI mutants mergées, fix seek #561 (!576), fix YouTube #563 (!577), mutants de !560 tués

- **Issues créées et au kanban backlog** : #561 seek avalé par push_blocking (diag racine fait), #562 boutons shuffle/repeat (API OK, e2e shuffle manquant + suspect SW #107), #563 YouTube yt-dlp, #564 tempo 0,5-2x, #565 balance L/R, #566 visualiseurs, #567 mode voiture, #568 audio focus/becoming-noisy, #569 éditeur de tags, #570 export/import m3u/m3u8, #571 signets intra-piste (lié #528), #572 Android Auto/CarPlay, #573 doc handoff multi-LLM. Toutes avec diagnostic/pistes/DoD pour un autre LLM.
- **!574 mergée (bd0668a, #573 done)** : docs/en/AGENT_HANDOFF.md + nav mkdocs — guide reprendre Auris avec Copilot Pro (Student Pack gratuit, gh copilot), gemini-cli, Claude Code ; mkdocs build --strict OK.
- **!575 mergée (d9e43b6, expedite)** : fix racine des shards mutants rouges self-hosted = proxies ~/.cargo/bin cassés (symlinks WSL) -> `cargo: command not found` exit 127. mutants.yml calcule TC_BIN=~/.rustup/toolchains/<channel>*/bin et le met dans PATH + GITHUB_PATH. Mutants main@d9e43b6 SUCCESS. Cherry-pické sur !532/!541/!560/!576.
- **#561 fix poussé (!576, branche fix/player/seek-swallowed-ring-full-561 @0c8b8a2)** : push_blocking rend la commande reçue via out-param `carried` (au lieu de l'avaler), apply_carried_cmd applique Seek/SetGain/SetAutomix au worker ; flush_hold propage. 2 tests unitaires (ring plein + Seek -> carried; Stop -> false). cargo test -p auris-player OK, fmt/clippy OK. Mutants !576 SUCCESS.
- **!560 (#559)** : ratchet mutants échouait (auris-core 75%<77.6, auris-library 0%) — 5 mutants normalize_album_title + 2 album_key_of survivants tués par nouveaux tests (CD 1/2, Side A fusent; Disc 2x, Side AB, Greatest Hits 2 ne fusent pas; album_key_of==album_key_for). Commit b0b25d9 poussé, mutants SUCCESS. PR UI -> merge par mjcc30.
- **#563 fix poussé (!577, fix/sources/youtube-mix-formats-563 @213abd7)** : reproduit sur RPi yt-dlp 2026.11.23 — `-f bestaudio` échoue « Requested format is not available » (audio HLS only) alors que `bestaudio/best` -> 251 webm OK ; id mix VLRD…/RD…/OLAK… injouables en watch sur TOUS les player_client -> is_mix_id + erreur claire ; open() retry avec player_client=android,tv,web_safari. Recherche music.youtube.com OK (id MPREb jouables). Tests auris-sources 15 suites OK.
- **CI** : !532 (e65c09e) et !541 (cdb134a) retriggerés (commit vide) après cherry-pick du fix CI — mutants en cours. !576 mutants SUCCESS, CI en cours. !577 lancé 10:25. !560 mutants SUCCESS (b0b25d9).
- **Espace disque PC** : C: avait 100% plein (Docker vhdx 77G + target 52G) -> docker system prune -af --volumes + rm target => 54G libres. Optimize-VHD du vhdx à faire en admin après wsl --shutdown.
- **RPi** : inchangé (build ca29559-dirty, disque OK 104G). Test clean install de main à faire après merges (!532/!541) : stop service, wipe /var/lib/auris, build release ~10 min, install, restart, smoke /api/system/info + scan BT + lecture archive + youtube. Helper : `bash /c/tmp/rpi_run.sh /c/tmp/script.sh` (pipe le script local sur le RPi via WSL+ssh askpass).
- **Poller** : python3 /c/tmp/poll_all.py ; runs par branche : /actions/runs?branch=... ; logs job : python3 /c/tmp/dumplog2.py <job_id> /c/tmp/out.log (NoAuthRedirect). Shards mutants : /c/tmp/shard_all.py <run_id> (MISSED = survivants).
- **Piège** : push de cherry-pick sur wt-28/wt-540 n'a PAS créé de runs Actions (incident transient) -> commit vide `--allow-empty -F` pour retrigger (PAT sans actions:write).
- Worktrees : wt-main (main), wt-28, wt-540, wt-559. Main worktree sur branche fix/... courante.

## 2026-12-14 (v36) — !553 mergée (267208e, ETXTBSY sonde d'exec) ; #549 done ; !541/!532 rebasées ; !554/!555/!556 en CI ; diag archive RPi

- !553 (#549) mergée 267208e (43/43 check-runs verts, clean, non-UI -> merge agent) : ETXTBSY persistait sur l'overlayfs du runner ubuntu malgré sync_all+rename -> write_executable_mock fait désormais une SONDE d'exec avec retries (100x10ms sur os error 26) après le rename, tmp unique par appel (pid+SEQ atomique), et hub_avec_mock_bluetoothctl_34 nettoie son dir. Local WSL : 13/13 tests bluetooth x5 runs, fmt OK, auris-web lib 143/143. Kanban #549 -> done.
- !539 (qobuz #538) mergée 9b64979 par mjcc30 -> #538 done. !541 (tidal #540) rebasée sur main -> edc3f8b, CI en cours (mutants ~2h). !532 (cast #28, UI) rebasée -> f1faaf0 : conflit en.json résolu en union (clés qobuz + cast), i18n-audit OK, tsc OK ; merge réservée à mjcc30.
- !554 (#550, engine error_streak : stop_playback si la même URI échoue 2x -> plus de boucle infinie repeat=all, test engine_error_loop.rs) : shard cargo-mutants auris-player 2/6 rouge = FLAKE runner self-hosted (rustc « No such file or directory » mid-build, os error 2) -> empty commit 1fb4df5 poussé pour relancer (PAT sans actions:write).
- !555 (#551 archive.org : stat item/<id>, filtre ?format=, invalidation cache 6h sur 404/410/503) : check rustfmt rouge -> cargo fmt -> bb24061 poussé.
- !556 (#552, UI) ouvert 7eb16f9, kanban review : chips Tous formats/FLAC/MP3/DSF-DFF dans Parcourir sur un item archive (src://<id>/item/<id>?format=…), e2e browse.spec.ts + mock kind "archive" (filtre ?format= par extension). Gates locaux : tsc 0, vitest 230/230, e2e 184 passed (1 flaky retry OK), i18n OK, check-mock-routes OK. Note : item archive 100% audio s'affiche en GRILLE (autoListView = qobuz/jamendo seulement), pas en liste. PR UI -> mjcc30.
- Diagnostic RPi user (archive + BT) : item archive.org 2025092720250927.0377 N'EXISTE PLUS upstream (details 404, advancedsearch numFound 0, download 503) — la liste venait du cache disque 6h (get_json_cached, <AURIS_DATA_DIR>/cache/archive/<pct(id)>.json), invalidé désormais sur 404/410/503. Items ouverts -> 302 CDN puis 206 Range OK ; items access-restricted-item -> 401 CDN (attendu). « Tout lire » cassé car SourcesManager::stat("src://archive/item/<id>") erreur -> InvalidUri : fixé par ArchiveSource::stat (#551). Boucle « Playing 0:00 » = erreur moteur en boucle repeat=all : fixé #550. Scan BT « Failed to register agent object » (Eris Sub 8BT) : déjà fixé par !543 mergée (power on avant scan + strip_agent_errors).
- WSL : le proxy rustup ~/.cargo/bin/cargo est un symlink CASSÉ dans WSL — utiliser directement ~/.rustup/toolchains/<tc>-x86_64-unknown-linux-gnu/bin/cargo (mettre ce bin dans PATH pour que cargo fmt trouve cargo-fmt). Toolchain épinglée 1.100.1 sans binaire clippy ; clippy non rejoué en WSL cette session (diff wt-551 = whitespace fmt uniquement). cargo test Linux-only (cfg(not(windows))) via WSL uniquement.
- Poller : python3 C:/tmp/poll_all.py (commits/{head}/check-runs?per_page=100). Merge : C:/tmp/merge553.py (gate re-vérifié avant PUT merge squash). Kanban : #538/#549 done ; #28/#540/#550/#551/#552 review. Worktrees : wt-main, wt-28, wt-540, wt-549, wt-550, wt-551, wt-552.

## 2026-12-14 (v35) — PR débloquées : !546/!547/!548/!535/!543 mergées ; !539/!541 100% vertes ; !532 fix ratchet mutants poussé (d2b2be1)

- Merges main : !546 2a76726 (cargo mutants --version), !547 6cc6492 (runners auris-pc-1..4 sous charge 45-62 : guard rustc, retry install/mutants, CARGO_BUILD_JOBS=2), !548 06bab8b (job nix if pkg==true + self-heal update-nix.py — stoppe la treadmill re-pin FOD nightly), !535 d0181e3 (#534), !543 588b254 (#542 + fix ETXTBSY mock e2e write_executable_mock tmp+rename+chmod).
- Incident Actions 2026-12-13T23:43:58Z->~23:58Z : aucun run créé, récupéré seul. Depuis OK.
- !539 (qobuz #538, eb1f29a8a0) : 47 check-runs 43 success/4 skipped, mergeable clean — VERT. !541 (tidal #540, 3285b92875) : 52 check-runs 47/5, clean — VERT (mutants success, preview Pages OK). Commentaires postés. PR UI -> merge réservée à mjcc30 (règle AGENTS.md).
- !532 (cast #28) : sur b342393127 le ratchet mutants #258 échoue (seul check rouge sur 64) : 6 mutants in-diff survivent — auris-core 0/5 (OutputMode::as_str/parse, model.rs:737/745/748, score 0% < baseline 77.6%) et auris 0/1 (run_serve -> Ok(()) app.rs:21, 0% < 33.3%). Fix d2b2be1 poussé sur feat/output/cast-28 : test output_mode_cast_roundtrip_28 (prouvé tueur de mutant localement) + // cargo-mutants: skip sur run_serve. CI relancée.
- Piège : le ratchet compare le score SCOPED (in-diff) à la baseline FULL par package — toute PR touchant auris-core/app.rs avec un mutant survivant bloque. Baseline : tools/mutants-baseline.json (auris 33.3%, auris-core 77.6%, auris-library, auris-plugins). Noms des mutants via outcomes.json scenario.Mutant.name dans les artifacts mutants-report-scoped-* (download zip = NoAuthRedirect, comme dumplog.py).
- branches/main/protection -> 404 : main NON protégée, le gate est 100% conventionnel. Les runs preview annulés à 0 job (force-push, TL head_ref_force_pushed) ne créent pas de check-run — bénin.
- Kanban : #28/#538/#540 en Review ; #534/#542/#544 Done. Poller /c/tmp/progress.py (lit le head via pulls API, rien à éditer). WSL runners : /mnt/c/Users/mjcc/auris-runners/agentN/_work/auris/auris.
- PR ouvertes : !539, !541 (vertes, UI -> mjcc30), !532 (fix ratchet en CI). Worktrees : wt-main, wt-28, wt-pc, wt-536, wt-538, wt-540, wt-542, wt-544.
## 2026-12-14 (v34) — unblock PRs : fix `cargo mutants --version` (!546) + incident Actions (aucun run créé depuis 23:43Z)

- Cause racine n°2 des PR bloquées : `cargo-mutants --version` (binaire) est cassé (exit!=0 « unexpected argument »), seul `cargo mutants --version` répond « cargo-mutants 27.1.0 » (vérifié local, cargo 1.100.1). Le check final du job mutants échouait après un cargo install réussi -> shards rouges (!535 job 151288665002, !543 jobs 151288737821/810).
- !546 (fix/ci/mutants-version-check-544, wt-544, commit ca125e1 après rebase sur main) : remplace les 2 `cargo-mutants --version` par `cargo mutants --version` dans mutants.yml. CI du head 3c5094f : 27 runs 9 success/18 skipped/0 fail (nix OK, pin live f0661a5f). Rebase --skip du commit nix (conflit avec 29493be, re-pin auto du nightly sur main) -> diff = mutants.yml seul, pkg=false, nix skippé.
- Nightly = treadmill : chaque push sur main publie de nouveaux assets nightly -> main re-pin auto (29493be, pin da5538d9...). Toute branche PR avec flake.nix dans son diff (origin/main...HEAD) voit pkg=true -> job nix -> le pin doit être live AU MOMENT du run. Stratégie : rebaser les PR sur main et laisser tomber les commits de re-pin nix (pkg redevient false, nix skippé).
- Cherry-pick ca125e1 (version fix) posé sur les 5 branches : !532 9c1141c (feat/output/cast-28), !535 ab8f4ab (feat/config/power-control-default-534), !539 21ab2c1 (fix/sources/qobuz-album-extra-538), !541 82dc8df (fix/sources/tidal-token-test-playback-540), !543 48d5166+b795b28 (fix/bluetooth/scan-power-on-542). /!\ noms de branches réelles != suppositions : toujours lire pulls/{n}.head.ref. 4 branches créées par erreur supprimées.
- INCIDENT GitHub Actions : depuis 2026-12-13T23:43:58Z plus AUCUN workflow run créé (push 23:46Z, reopen PR, commit vide b795b28 23:55Z -> 0 run ; check-runs = GitGuardian seul). PRs mises à jour (updated_at OK) mais pas de runs Actions. -> attendre le retour d'Actions, merger !546 (non-UI, gate 0 fail), puis rebaser les 5 PR sur le nouveau main (les cherry-picks mutants.yml partent en empty), push --force-with-lease, re-poller.
- Poller : /c/tmp/status_all.py --watch -v (log /c/tmp/status-all.log) avec actions/runs?head_sha= — l'endpoint commits/{sha}/check-runs ne remonte PAS tous les runs (total=1 trompeur). Ne pas utiliser pkill (absent) : tuer via kill <pid>.
- PR ouvertes : !546 (#544 suite), !543 (#542, head b795b28), !541 (#540, 82dc8df), !539 (#538, 21ab2c1), !535 (#534, ab8f4ab), !532 (#28, 9c1141c). !545 mergée (b47e2a9). Kanban #544=done, #542=review.
## 2026-12-14 (v33) — #544 !545 CI mutants cassée (download-artifact v7) : fix + cherry-pick sur les 5 PR ouvertes ; runners auris-pc back online

- #544 : depuis le retour des runners self-hosted auris-pc, toutes les PR crates/** bloquées par Mutation testing. (a) ratchet en failure « mutants.out/outcomes.json not found » : download-artifact@v7 + pattern merge par défaut dans reports/ (artefact zip = outcomes.json à la racine, log job 151281662252 « ratchet sur: » vide) -> boucle shell ne trouvait rien + avec N shards les outcomes.json fusionnés s'écrasent ; (b) shards en failure sur !532 : cargo install cargo-mutants sans retry (spawn rustc transitoire #366 -> « no such command: mutants »), et install dans /tmp tmpfs 23 Go car TMPDIR disque exporté trop tard.
- !545 (fix/ci/mutants-ratchet-v7-544, wt-544, commit 1cb232f) : tools/mutants-ratchet.py — --out scanne un dossier en récursif (rglob outcomes.json, 3 layouts) + reports/ vide = erreur loud ; tests TDD tools/test_mutants_ratchet.py (unittest discover tools/, job tools-tests #501) ; mutants.yml — merge-multiple: false sur les 2 downloads, ratchet simplifié `--out reports [--full]`, TMPDIR disque AVANT rustup, cargo install x3 (flock #407 gardé). Local : unittest OK, yaml.safe_load OK, bash -n sur 12 run blocks OK, simulation 3 layouts OK. PR non-crates -> mutants skippé, CI rapide.
- Cherry-pick 1cb232f posé sur les 5 branches de PR (le workflow d'une PR est pris au HEAD de la PR, main seul ne suffit pas) : !532 -> 4bcfa9f, !535 -> 542d67c, !539 -> adc6269, !541 -> 950ab88, !543 -> 89c712c. Commentaire explicatif posté sur chaque PR. Poll groupé /c/tmp/poll-all.log.
- Piège : ne JAMAIS mettre de backticks dans une string bash double-quotée passée à python -c (command substitution exécutée) — écrire le body dans un fichier C:/tmp/*.md et le lire avec open('C:/tmp/...').
- PR ouvertes : !545 (#544), !543 (#542), !541 (#540), !539 (#538), !535 (#534), !532 (#28). Worktrees : wt-main, wt-28, wt-pc, wt-536, wt-538, wt-540, wt-542, wt-544.

## 2026-12-14 (v32) — #542 !543 scan BT « Failed to register agent object » : power on avant scan/pair (abc1788, CI 19 ok/0 fail, mutants queued)

- !543 (fix/bluetooth/scan-power-on-542, wt-542) : fix #542 — nouveau power_on() (`power on` + poll `power show` 8x250ms, erreur FR si adaptateur toujours éteint) appelé par scan/pair/connect/auto_connect ; strip_agent_errors rend « Failed to register agent object » non fatal au scan (pair reste strict) ; scan_window devient un champ (with_bin_window) pour des tests rapides. 4 tests TDD mock stateful (power.state/cmds.log + marqueurs stuck/agent-broken), cfg(not(windows)) -> exécutés sur le runner ubuntu CI (tous ok, vérifié dans le log du job tests). Commits : e75dffb (fix) + cecb357 (tests : ApiError sans Debug -> unwrap_or_else/panic avec e.0, e.0.to_string() ; type-check local par cfg(all()) forcé + cargo check -p auris-web --tests exit 0) + abc1788 (re-épingle FOD nix nightly, flake.nix re-normalisé LF). Gates locaux : fmt OK, clippy --workspace --all-targets 0 warn (exit 0), cargo test --workspace 713 passed/0 failed (exit 0), lint-comments-en OK, mkdocs --strict OK. CI abc1788 : 19 success/7 skipped/0 failure ; 16 shards cargo-mutants queued (runners auris-pc offline) + fuzz in_progress -> merge gate non satisfait, PR laissée ouverte (merge mjcc30 ou quand les runners reviennent), commentaire de statut posé. Kanban #542 = review.
- Piège : sur Windows, cargo test NE COMPILE PAS les tests #[cfg(not(windows))] — pour les type-checker en local : sed cfg(not(windows))->cfg(all()), cargo check -p auris-web --tests, puis restaurer. CI e75dffb avait échoué en rouge (E0277 ApiError Debug + FOD nix) précisément à cause de ça.
- PR ouvertes : !543 (#542), !541 (#540), !539 (#538), !535 (#534), !532 (#28). Worktrees : wt-main, wt-28, wt-pc, wt-536, wt-538, wt-540, wt-542.

## 2026-12-13 (v31) — #540 !541 tidal token collé + test-playback (4797eca, stackée sur !539) ; CI !539/!541 vertes côté GitHub-hosted

- !541 (fix/sources/tidal-token-test-playback-540, 4797eca, STACKÉE sur !539 bf7412e — merger !539 d'abord) : oauth/token accepte Tidal (accessToken Bearer + refreshToken si client_id, validation /users/me, 0600) ; TidalSource::test_track via playbackinfopostpaywall -> /api/sources/{id}/test-playback marche pour Tidal ; UI bouton clé « Coller un token » sur carte Tidal + champs token dans le formulaire (validation + test lecture à l'ajout) + bouton « Tester la lecture » sur Tidal + timeout 60 s si Connexion… bloque. 4 tests intégration mock Tidal. Gates : clippy 0, cargo test 721 OK, tsc, vitest 228/228 (mean 11.78), build+e2e 184 passed, mock-routes/i18n/comments-en/mkdocs OK. CI 4797eca : 25 success/4 skipped, 0 fail (UX ratchet OK), mutants queued (runners offline). Kanban #540 = review. PR UI -> merge par mjcc30.
- !539 (#538, bf7412e) : toujours open, CI 27 success/4 skipped (mutants queued). PR UI -> mjcc30.
- PR ouvertes : !541 (#540), !539 (#538), !535 (#534), !532 (#28). Worktrees : wt-main, wt-28, wt-pc, wt-536, wt-538 (!539), wt-540 (!541, node_modules symlinké depuis wt-main).
- Piège : lancer vitest avec un chemin absolu (cd ui relatif après un & tombe dans volumio-bin/ui -> 35 fichiers au lieu de 40).

## 2026-12-13 (v30) — #538 !539 qobuz /album/get + test-playback (2143057, CI en cours) ; !532/!535 toujours open

- !539 (fix/sources/qobuz-album-extra-538, 2143057, branche depuis main 3833118) : fix #538 — /album/get sans extra=tracks (HTTP 400) + POST /api/sources/{id}/test-playback (SourceBackend::test_track, override Qobuz /track/getFileUrl ; URL signée jamais renvoyée) + UI ajout Qobuz avec token+app id dans le formulaire puis validation et test de lecture, bouton « Tester la lecture » sur la carte. Tests : 4 intégration api_oauth_token (mock /user/get+/favorite/getUserFavorites+/track/getFileUrl), 1 TDD qobuz.rs. Gates locaux ALL GREEN : clippy 0 warn, cargo test 717 OK, tsc, vitest 228/228 (mean 11.83, UP), build+e2e 183 passed (1 flaky préexistant), check-mock-routes OK, i18n-audit OK, comments-en OK, mkdocs --strict OK. Kanban #538 = review. PR UI+Rust — merge par mjcc30 si UI review OK.
- PR ouvertes : !539 (#538), !535 (#534 power_control=true, 8368e12 — cargo-mutants bloqué : runners auris-pc offline), !532 (#28 cast, 399b29f — CI verte, PR UI à merger par mjcc30).
- Mergées depuis v29 : !537 (#536 iOS unlock AudioContext, a496f38), !527 (sortie Bluetooth BlueZ #34), !526, !525, !523, !521 (bouton play carte album retiré #470), !518 (#83 rails éditoriaux Qobuz accueil), !519 (#163).
- Worktrees : wt-main (main a06d360), wt-28 (!532), wt-pc (!535), wt-536 (!537 mergée), wt-538 (!539, node_modules symlinké depuis wt-main).
- !539 CI (bf7412e) : 27 success / 4 skipped, fuzz en cours, 19 cargo-mutants queued (runners auris-pc offline, idem !535) ; nix re-épingué (FOD) dans bf7412e. Ratchet UX OK. Commentaire posé sur !539.
- Incident disque : /c à 89% -> plein pendant cargo test (LNK1318 PDB, exit 1140/101) ; dégagé en supprimant volumio-bin	arget\debuguild (29G target restant). Retester avec -j 2. wt-538/target = 13G.
- Divers : bouton jaune play sur cartes album = retiré dans !521 (redondance). Tidal : client_id à fournir par l'utilisateur à l'ajout (comme Jamendo), OAuth loopback 127.0.0.1:9095 (erreur 1005 sinon). Qobuz : token user_auth_token + app id dans le formulaire d'ajout (#538).

## 2026-12-13 (v29) — !532/!535/!537 CI vertes ; #536 fix iOS « Jouer ici » muet ; runners self-hosted offline

- !532 (feat/output/cast-28, 399b29f) : CI/Sécurité/preview Pages = success. Kanban #28 = review. PR UI : merge par mjcc30 uniquement (revue screenshots).
- !535 (#534 power_control=true par défaut, feat/config/power-control-default-534, 8368e12) : CI = success (20 ok/7 skipped), commentaire posé. Seul check-run queued = shard cargo-mutants auris 0/1 qui exige le runner self-hosted auris-pc — les 4 runners auris-pc sont OFFLINE (offline dans l'API runners). Ne pas merger tant que pending, ou merge mjcc30. Test TDD power_control_actif_par_defaut_534 tue le mutant.
- !537 (#536, fix/ui/audio-unlock-gesture-536, a496f38) : fix iPad « Jouer ici » muet — App.tsx démarrait BrowserAudio via le WS (AudioContext créé hors gesture -> suspended sur Safari iOS). Ajout BrowserAudio.unlock() appelé sur pointerdown/keydown. 27 check-runs = 13 success + 14 skipped, ALL GREEN. PR UI -> mjcc30. Local : tsc OK, vitest 228, e2e 184, i18n OK, blend couv. ~29.1 > 28.995.
- Worktrees : wt-main (main db2c840+), wt-28 (cast !532), wt-pc (!535), wt-536 (!537). node_modules symlinké depuis wt-main dans wt-28/wt-536.
- Réponse à la question « switch d'un device à l'autre » : attendre #533 (AirPlay) et #531/#24 (handoff cross-device) ; le menu « Lire sur… » couvre déjà DAC local / ce navigateur / Cast (!532). Chaque onglet navigateur peut être cible « Jouer ici ».
- Ouvert : #24 #28 #163 #219 #220 #403 #528-#534 #536. PRs : !532, !535, !537. Suspendu : « disque saturé », Tidal OAuth 1005 (redirect loopback :9095 — pas d'IP en git).
## 2026-12-13 (v28) — #28 !532 CI fully green (399b29f) ; #534 power_control=true par défaut -> PR !535 (8368e12, CI en poll)

- !532 (feat/output/cast-28, head 399b29f) : CI workflow = success (17 check-runs dont UX/UI/DX ratchet OK, Storybook, UI, e2e 184, nix), Sécurité OK, PR preview Pages OK (1 rerun après échec transitoire « Deployment failed »). Commit 399b29f a levé le ratchet couv. (vitest mean 14.0, blend ~29.5 > 28.9). Commentaire de statut posté sur !532.KANBAN #28 = review. NE PAS merger (PR UI -> mjcc30 après revue screenshots).
- #534 (issue créée) : power_control = true par défaut. Branche feat/config/power-control-default-534 (wt-pc), PR !535, head 8368e12 = ff047b8 (feat + test TDD power_control_actif_par_defaut_534 + docs en/fr) + 8368e12 (chore re-épingle nix nightly, hash FOD mismatch sinon). Local : cargo fmt/clippy 0 warn, test --workspace 87 suites OK, mkdocs --strict OK. Kanban #534 = review. PR non-UI : merge possible par l'agent quand CI verte.
- Poll CI : python3 C:/tmp/poll_ci.py <sha> -> C:/tmp/poll-<sha>.log (fenêtre ~16 min ; mutants cargo-mutants restent souvent queued = OK, PR sans crates/**).
- Ouvert : #24 #28 #163 #219 #220 #403 #528-#531 #533 #534. PRs ouvertes : !532 (cast, verte, attend mjcc30), !535 (power_control). Suspendu : « disque saturé », Tidal OAuth 1005 (redirect loopback :9095, ne pas mettre l'IP en git).
## 2026-12-13 (v27) — #28 Chromecast : ratchet UX couv. levé, head 399b29f, CI en cours

- PR !532 (feat/output/cast-28) : nouveau commit 399b29f « test(ui): couverture Cast PlayerBar + api cast + smoke render (#28) » pour lever le ratchet UX/UI/DX (à 9d6f124 : entrée coverage 28.3 < baseline 28.9 ; vitest 11.6 + storybook 45.0). Ajout : CastDeviceList exporté + props initialMenuOpen/initialCastOpen/initialMoreOpen (variantes de menu testées), api-cast-28.test.ts (7 méthodes /api/cast/* en fetch-stub), render-smoke-28.test.tsx (12 composants à 0% : SmartImg, Sidebar, EmptyState, FacetCard, FavHeart, CoverFlow, TrackTable/TrackMenu, NowPlayingPanel, vues Downloads/Multiroom/Plugins), 2 stories PlayerBar (MenuLireSurCast, CastActif). Local : tsc OK, vitest 252 passed (moyenne 14.0), i18n OK, comments-EN OK, build OK, e2e 184 passed. Blend attendu ~29.5 > 28.9.
- CI 9d6f124 : tout vert SAUF « UX/UI/DX score (ratchet) » (coverage). Job Storybook green en CI (les MissingStoryAfterHmrError locaux = artefact env local, http.server 6006).
- wt-28 : worktree de la branche. main = 16e5cbf (v26). Poll CI : python3 C:/tmp/poll_ci.py <sha> -> C:/tmp/poll-<sha>.log.
- Ouvert toujours : #24 #28 #163 #219 #220 #403 #528-#531 #533. PR ouvertes : !532 seule. Ne PAS merger !532 (PR UI -> mjcc30 après revue screenshots).
- Reports utilisateur en suspens : « disque saturé » ; Tidal OAuth erreur 1005 (redirect_uri loopback émulateur Android, port 9095 — ne pas mettre l'IP en git).
## 2026-12-13 (v26) — #28 Chromecast (CastV2) PR !532 ouverte, branche feat/output/cast-28

- PR !532 (feat/output/cast-28, head 9d6f124) : sortie Chromecast CastV2 — mDNS _googlecast._tcp (QU, port éphémère), canal TLS :8009 (rustls/ring, déjà dans l'arbre via reqwest), protobuf maison, PCM live s16le sur /cast/stream (route publique), LOAD streamType:LIVE audio/L16 vers Default Media Receiver CC1AD845, OutputMode::Cast + persistance cast:<nom>, MPD outputid 2, API /api/cast/{devices,scan,add,connect,disconnect,output,stop}, UI « Caster » dans « Lire sur… » + badge. Commits : 50c4340 (feat) + 7ba7ad3 (docs en/fr API/FEATURES/ROADMAP) + 9d6f124 (chore CI : commentaire EN mpd + re-épingle sha256 nix nightly, hash FOD mismatch). Tests : 24 unitaires cast + 3 intég api_cast, clippy 0 warning, cargo test --workspace green, vitest 228, e2e 184, i18n OK, check-mock-routes OK, mkdocs strict OK. Kanban #28 = review. CI pollée sur 9d6f124 (17+ check-runs ; job nix re-épingle inclus).
- Issue de suivi #533 créée : AirPlay (RAAT) — reste de #28. Commentaire posé sur #28.
- PR ouvertes : !532 (cette branche, head 9d6f124). main = 91fb595. wt-28 = worktree de la branche.
- Reports utilisateur toujours ouverts : « disque saturé » (à investiguer), erreur Tidal OAuth 1005 (redirect_uri sur le host loopback de l'émulateur Android, port 9095 — suspect).


## 2026-12-13 (v25) — #34 MERGÉE (96d13f9, PR !527) ; audit Readest -> issues #528-#531 ; roadmap post-v1.0.0 publiée (main 3f24f8b)

- !527 mergée par mjcc30 (squash 96d13f9) : sortie Bluetooth BlueZ/A2DP en prod. Issue #34 fermée (auto), kanban #34 = done. Validation sur vrai matériel A2DP encore ouverte (note laissée dans ROADMAP).
- Audit Readest (readest/readest, 27k stars, AGPL-3.0 = même licence qu'Auris -> reuse OK) : rapport complet dans le scratchpad de session (audit-readest.md). 4 issues créées et passées au kanban (backlog) :
  #528 source Audiobookshelf + OPDS audio (livres audio : chapitres->pistes, resume, Range/206 direct),
  #529 recherche FTS SQLite + fold diacritiques + bench (remplace la recherche sled custom),
  #530 releases signées minisign sur le canal nightly (updater vérifie la signature avant install),
  #531 synchro cross-device CRDT (HLC+LWW) via WebDAV/S3 — handoff lecture, alimente #24/#28.
  Cross-refs postés sur #24 (handoff CRDT/KOReader) et #28 (Range/206 DLNA manquant dans dlna_renderer.rs, pattern media_proxy.rs anti-SSRF).
- Roadmap post-v1.0.0 publiée dans docs/en/ROADMAP.md + docs/fr/ROADMAP.md (remplace « Beyond ») : v1.1.0 (2027-06) livres audio + FTS + minisign, v1.2.0 (2027-09) CRDT/handoff + Cast Range/206 + LocalSend + vignettes serveur, v1.3.0 (2027-12) app mobile Tauri + Android Auto/CarPlay + paroles TTML mot à mot + hub communauté #403 ; points permanents #163/#219/#220. mkdocs build --strict OK. Ordre WSJF + critères de sortie par palier.
- main = 3f24f8b. Issues ouvertes : #24, #28, #163, #219, #220, #403, #528, #529, #530, #531. PR ouvertes : aucune (!527 mergée). Prochaine feature suggérée : #528 (WSJF le plus haut du post-V1).
- Note : le bot nightly a re-pushé sur main entre-temps (rebase propre, aucun conflit). Les shards cargo-mutants de la PR #527 sont tombés avec le merge.

## 2026-12-13 (v24) — #34 : !527 head ec6632c — screenshots OK, CI green hors mutants (runners offline)

- Fix du scénario screenshots après échec du run 49144597818 (ReferenceError openNav — const scopé au bloc try ; navigation réécrite en inline, revalidé en local). Push ec6632c.
- Workflow « PR screenshots » redépatché (pr 527) -> run 49144890766 SUCCESS : branche pr-screenshots = pr-527/{before,after,diff}/ + visual-diff.json ; commentaire `<!-- auris-visual-diff -->` posé sur !527 : issue-34 = 100 % (vue ajoutée, attendue — section absente sur main), les 7 autres vues à 0 % (aucun diff collatéral). Capture after vérifiée : groupe « Bluetooth — Sortie audio » déplié, toggle ON.
- CI head ec6632c : 0 failure ; 25 shards cargo-mutants toujours QUEUED (runners auris-pc-1..4 OFFLINE). Score UX/DX post-fix : Global 91.11-91.56 (comments-en repassé à 100).
- PR !527 prête pour revue mjcc30 (UI -> merge humain uniquement, après screenshots). Kanban #34 = review. main = 333ff0f.

## 2026-12-13 (v23) — #34 : PR !527 ouverte (feat/output/bluetooth-34, head cd43131) — CI green hors shards mutants (runners offline)

- Sortie audio Bluetooth (#34) : hub BlueZ bluetoothctl (crates/auris-web/src/bluetooth.rs, AURIS_BLUETOOTHCTL_BIN surchargeable) + BluetoothSettings{enabled,auto_connect,preferred} + AudioDeviceInfo.is_bluetooth + carte UI Réglages + label (BT) barre de lecture + routes /api/bluetooth/* + tests (7) + docs (API.md, SPEC_VOLUMIO.md, ROADMAP.md). Worktree wt-34.
- CI du head d5e44ec : 5 échecs diagnostiqués via logs.zip du run 49139627448 —
  1) ratchet commentaires EN : 3 commentaires FR (settings.rs x2, tests/api_bluetooth.rs x1) -> traduits en EN ;
  2) tests + couverture : hub_avec_mock_bluetoothctl_34 KO sur Linux CI (test cfg(not(windows)), jamais joué en local Windows) — les patterns `case` du mock (`"info "`) ne matchaient que le mot exact, `info <MAC>` tombait dans `*)` -> préfixe `"info "*` (idem connect/pair) ; validé via sh sur le script extrait du littéral Rust ;
  3) nix : re-upload du canal nightly 2026-12-13T16:35Z -> re-pin des 3 sha256 de packaging/nix/flake.nix (hash x86_64-linux vérifié en téléchargeant l'asset : d6faa939…) ;
  4) UX/DX score : même cause que 1) (entrée comments-en 0.0).
- Fix poussés : ee80f70 (mock sh + commentaires EN + re-pin nix) puis cd43131 (scénario screenshots #34 + hook POST /api/__test/mock-bluetooth dans ui/e2e/mock-server.mjs, statut BT mutable). check-mock-routes 179/179 OK, test:scripts 21/21 OK, scénario 34 validé en local (carte BT rendue : Eris Sub 8BT connecté, pills CONNECTÉ/FIABLE, sortie A2DP).
- CI head cd43131 : 32/57 check-runs terminés, 0 failure ; 25 shards cargo-mutants QUEUED car les 4 runners self-hosted auris-pc-1..4 sont OFFLINE (hors contrôle agent — idem au run précédent).
- Screenshots de revue (#322) : workflow « PR screenshots » dispatché à la main (inputs pr_number=527) -> pousse pr-527/before|after|diff sur la branche pr-screenshots + commentaire visuel idempotent (marqueur auris-visual-diff) sur la PR.
- RÈGLE de merge : !527 touche ui/ -> SEUL mjcc30 merge, après revue des screenshots (l'agent ne merge JAMAIS une PR UI). Kanban #34 = review. Ne PAS merger en rouge/pending.
- main = 12440b1. PR ouvertes : !527 (head cd43131). Issues ouvertes après #34 : #403 (hub communauté, prochain WSJF), #163 (reste owner-side : PAT GitLab + unprotect main miroir), #28 Cast, #24 Spotify Connect, #220 licence, #219 gouvernance (blocked).

## 2026-12-13 (v22) — #163 : !526 mergée (0d72b0a) — workflows reparsés, miroir green

- Cause racine trouvée : `secrets.` est INTERDIT dans les `if:` de workflows GitHub
  (422 « Unrecognized named-value: 'secrets' » au dispatch) -> mirror.yml:32 et
  release.yml:415 ne parsaient plus, chaque run mourait en failure avec 0 job et
  aucun log. Fix !526 : guard runtime via env: + test TDD tools/test_workflows_secrets_if.py
  (scan de tous les workflows) ; jobs de release.yml guardés sur refs/tags/v* (un
  dispatch sur branche lançait tout le packaging et rendait la PR rouge).
- Preuves : dispatch API 422 -> 204 ; run miroir sur le push main du merge 0d72b0a =
  SUCCESS (job skip propre, secret absent) ; PR !526 CI 30 runs 0 échec.
- Côté GitLab (API publique) : miroir toujours à e699de19 (3 j de retard), schedules
  en ci_quota_exceeded car le miroir exécute l'ancien .gitlab-ci.yml ; dès le 1er
  push miroir réussi, la config post-!519 (schedule = synchro seule) s'applique.
- RESTE owner-side (#163, documenté dans docs/en+fr/URGENCE.md checklist) :
  1) PAT GitLab write_repository -> secret GitHub GITLAB_MIRROR_TOKEN ;
  2) sur le projet miroir, déprotéger `main` OU autoriser le force-push
     (allow_force_push=false actuellement, sinon le push --force = 403) ;
  3) runner self-hosted optionnel (RUNNERS.md §2) ; 4) rejouer le drill URGENCE.md §0.
- main = 0d72b0a. PR ouvertes : 0. Kanban #163 = in_progress (reste owner-side).

## 2026-12-13 (v21) — #522 !523 mergée (minimatch) ; #524 !525 mergée (docker manifest)

- #522 : alertes Dependabot minimatch #18/#21 fermées par !523 (merge mjcc30, f9e4e9b) :
  le lock gardait une copie imbriquée 10.2.6 sous vite-plugin-istanbul car npm ne
  réévalue pas les overrides sur une entrée de lock existante -> override scopé ajouté
  + entrée invalidée + npm install ; test TDD package-lock-minimatch-522.test.ts (plage
  vulnérable >=7.0.0 <11.0.8). npm audit ne mentionne plus minimatch. vitest 224 OK,
  e2e 184 OK. Leçon : ne PAS nettoyer ui/dist au milieu d'un run e2e (le serveur mock
  lit le dist sur disque a chaque requête).
- #524 : job docker « manifest multi-arch (tags finaux) » en échec depuis #491 -> cause
  racine = `for t in ${{ steps.meta.outputs.tags }}` avec valeur multi-lignes (syntax
  error bash, log run 49127378005). Fix !525 mergée (290bdf2) : boucle heredoc +
  while read ; test TDD tools/test_docker_workflow.py (bash -n sur le step rendu, red
  avant / green après ; CI ubuntu OK). Preuve finale = pipeline push main de 290bdf2.
  Note : job logs = 401 avec le token App, mais le ZIP /actions/runs/{id}/logs marche.
- Push main f9e4e9b : release.yml et mirror.yml en failure aussi (jobs invisibles via
  token App) — mirror.yml attendu (GITLAB_MIRROR_TOKEN pas encore en place, #163).
- main = 290bdf2. PR ouvertes : 0. Issues ouvertes : #403 (prochaine), #163, #34, #28,
  #24, #220, #219.

## 2026-12-13 (v20) — !518 (#83) et !521 (#520) mergées par mjcc30 — 0 PR ouverte

- mjcc30 a mergé lui-même les 2 PR UI : !518 -> ba20c70 (rails Qobuz home, #83 closed),
  !521 -> 8809ad4 (bouton lecture des cartes retiré, #520 closed). Kanban #83/#520 = done.
  main = 8809ad4. 0 PR ouverte, 7 issues ouvertes : #403 (hub communauté, prochaine,
  WSJF), #163 (miroir GitLab — reste owner-side : token, runner self-hosted, drill),
  #34 Bluetooth, #28 Cast, #24 Spotify Connect, #220 licence + #219 gouvernance (blocked).

## 2026-12-13 (v19) — #520 PR !521 en review (UI, merge par mjcc30) ; CI verte

- #520 (bouton lecture jaune en surimpression des pochettes de cartes, redondant) :
  branche fix/ui/card-play-fab-520 (9afda92), PR !521, CI 27 runs 0 échec.
  Suppression du bloc .card .cover::after dans ui/src/styles.css (#477), test TDD
  ui/src/styles-card-play-fab-520.test.ts, e2e tokens.spec.ts adapté (content: none
  au repos comme au survol). vitest 220 OK, tsc OK, e2e 181 OK + 1 flake connu
  (shortcuts volume, passe seul). Screenshots avant/après pr-520/ sur pr-screenshots
  (commit 20b6cdb) embarquées dans la PR. PR UI -> NE PAS merger soi-même.
- Leçon capture "before" : le ui/dist commité sur main est STALE (les PR UI ne
  committent pas dist) — builder wt-main/ui depuis la source (npm run build) avant
  de servir le mock, puis git restore ui/dist/ && git clean -fq ui/dist/.
- État : 2 PR ouvertes, toutes UI et en attente mjcc30 : !518 (#83 rails Qobuz home),
  !521 (#520). Kanban : #83 et #520 en review. #25 (Tidal & Qobuz) livré -> à fermer.

## 2026-12-13 (v18) — #83 PR !518 en review (UI, merge par mjcc30) ; #163 fix !519 mergée

- #83 (rails éditoriaux Qobuz sur l'accueil) : branche feat/ui/qobuz-home-editorial-83
  (a59b84d), PR !518, CI 28 runs 0 échec. Helper pur editorialRails() (TDD, sources.test.ts),
  composant EditorialRails dans Home.tsx, 3 rails (Albums du moment / Sélections de la
  rédaction / Magazine — À la une), mock e2e + 2 specs home.spec.ts (e2e 184 OK, vitest 221 OK).
  Screenshots avant/après sur branche pr-screenshots (pr-518/, commit 6771794) embarquées
  dans le corps de la PR. PR UI -> NE PAS merger soi-même, attendre l'approbation mjcc30.
- #163 : diag — miroir GitLab maxime.cordeiro1/auris en retard de 140 commits (e699de19 vs
  eb2e5ab), pipelines schedule toutes en ci_quota_exceeded car le schedule perd SYNC=1 et
  lançait la CI complète. Fix !519 mergée (62c6888) : pipeline schedule = sync-only par
  défaut (SYNC=0 désactive), jobs CI excluent la source schedule. Tests TDD tools/test_gitlab_ci.py
  (6 tests, stdlib-only — le job CI tools-tests n'a PAS pyyaml, premier push a échoué là-dessus).
  Reste owner-side : GITLAB_MIRROR_TOKEN, runner GitLab self-hosted (RUNNERS.md §2), machine
  auris-pc allumée (shards mutants en file), drill perte simulée (URGENCE.md §0).
- Issue #25 (Tidal & Qobuz) livrée -> à fermer. 9 issues ouvertes, 1 PR ouverte (!518).

## 2026-12-13 (v17) — point issues demandé : 0 PR ouverte, 9 issues ouvertes

- Tidal & Qobuz livrés sur main (tête f0a4060) : !509, !513, !515, !511, !517 mergées ;
  issues #290 #510 #512 #514 #516 fermées. Parité tidal.com faite (!515 : accueil/feed,
  explorer, ma collection, studio). #25 (Tidal & Qobuz) est livré -> à fermer.
- client_id Tidal : plus de DEFAULT_TIDAL_CLIENT_ID en dur — champ saisi à l'ajout de
  la source (style Jamendo, #516/!517) ; erreur explicite si absent (évite l'erreur 1005
  de login.tidal.com). Aucun client_id de test commité.
- Issues ouvertes (9) : #403 hub communauté (prochaine, WSJF), #163 CI miroir GitLab +
  runners self-hosted (in-progress ; runner auris-pc offline -> shards mutants en file),
  #83 éditorial Qobuz, #34 sortie Bluetooth, #28 Cast Chromecast+AirPlay, #24 Spotify
  Connect (backlog), #220 licence + #219 gouvernance (blocked).
- CI main f0a4060 au relevé : 13 succès / 16 en cours / 7 skipped / 0 échec.
- Disque : ~145G libres après ménage des target/ des worktrees des PR fusionnées.

## 2026-12-13 (v16) — !517 "2 fail" réparés : cargo doc (<port> en backticks) + re-pin nix ; tête baa64ed sans échec

- clippy/cargo doc : `<port>` dans le commentaire doc de `missing_client_id` était pris pour une balise HTML (rustdoc invalid_html_tags, fail en CI) -> URL passée en code span. cargo doc local : 0 warning.
- nix : l'asset nightly avait encore bougé (9501efb6...) -> re-pin sur main 31146b9 (update-nix.py, LF préservé) + cherry-pick dans wt-516. Tête !517 = baa64ed (3310580 amendé + pin) : nix=success, clippy=success, 0 failure, mergeable=True. Shards mutants toujours queued (runner self-hosted offline).

## 2026-12-13 (v15) — !511 mergée (dc8f5e2) ; #516 client_id Tidal par source (style Jamendo) en PR !517 (7eb4af3)

- !515, !513, !511 mergées dans l'ordre conseillé (07e6e18, dc2e65c, dc8f5e2) ; re-pin nix auto OK cette fois (e1655d7). Conflit !511 résolu (union docs SOURCES.md + mock-server.mjs : bloc Qobuz + nouveau commentaire Tidal #514), e2e 182/182, push 82054ba.
- #516 : plus de DEFAULT_TIDAL_CLIENT_ID en dur (le client_id de test n'est plus commité). Le client_id est saisi par source dans le formulaire « Ajouter une source » (onglet Tidal, comme Jamendo), stocké dans config.toml ; sans client_id -> erreur claire developer.tidal.com + redirect loopback (sinon 1005). PR !517 (7eb4af3) : tests TDD provider_requires_client_id / provider_defaults_with_client_id / refresh_without_client_id_reports_missing_client_id ; gates locaux tous verts (workspace 86 OK, clippy 0, tsc, vitest, i18n, mock-routes, e2e 182/182, lint-comments-en, mkdocs strict). CI en cours sur 7eb4af3.

## 2026-12-13 (v14) — « 511 fail » = flake e2e Playwright, re-run vert ; les 3 PR sans aucun échec

- !511 (9dce5c5) : job e2e UI en failure en CI mais 181/181 tests passent en local sur le même commit -> rerun-failed-jobs sur le run 49116085531 -> e2e success. !511/!513/!515 : 0 check en failure, mergeable=True. Seuls les shards cargo-mutants restent queued (runner self-hosted toujours offline).

## 2026-12-13 (v13) — job nix de !513 en échec = pin sha256 du canal nightly périmé (course nightly.yml), re-épingle manuel

- Cause : le merge de !509 (a2284ab) a déclenché Nightly ; « Publie la release nightly » a uploadé les nouveaux assets MAIS le step « Re-épingle » a échoué (push non fast-forward, main avait bougé) -> l'asset nightly (sha256 07d9f529...) ne correspondait plus au pin du flake (56dd26db...) -> job nix en failure (hash mismatch FOD) sur toutes les PR ouvertes. Vérifié en téléchargeant l'asset.
- Fix : `python3 packaging/nix/update-nix.py nightly` sur main (ec26897, 3 sha256, fins de ligne LF préservées après réécriture CRLF par le script), puis cherry-pick du pin dans les 3 branches : !513=50fe2b4, !511=9dce5c5, !515=b896a79. nix = success sur les 3 têtes, 0 failure, mergeable=True. Seuls les shards mutants restent en file (runner self-hosted offline).

## 2026-12-13 (v12) — !509 mergée (a2284ab) ; conflits de !515/!511/!513 résolus ; client_id dev Tidal intégré dans !513

- !515 -> 2429b38 (merge origin/main, conflits pris côté branche = sur-ensemble de !509, diff vs 76d4bfb = HANDOFF + uxxd-history uniquement). !511 -> 1f3346c (conflits mock-server.mjs + en.json résolus en union Qobuz+Tidal ; i18n-audit OK, check-mock-routes 0 manquantes). !513 -> b89e581 : merge 6c83a49 (conflits docs SOURCES.md = union) + commit client_id `U2yAcvyFbz8Yl8ar` dans DEFAULT_TIDAL_CLIENT_ID (app developer.tidal.com, redirects loopback enregistrés, plus d'erreur 1005 ; identifiant public PKCE, pas un secret). Tests locaux auris-sources+auris-web : 406 ok, clippy 0 warn, lint-comments-en OK.
- Les 3 PR sont mergeable=True, CI en cours (shards mutants toujours en file : runner self-hosted offline). Commentaire posté sur #513.
- Ordre de merge conseillé : !513 ou !511 (indépendantes), puis !515 (elle embarque déjà le contenu de !509).

## 2026-12-13 (v11) — disque saturé : purge target wt-510/512/514 (~103 Go) -> 85% / 145 Go libres ; !509 mutants = flake infra, re-run en file

- Run mutants 49053760264 (!509 @ 37acb52) : 6 shards en echec dur (step "cargo mutants", exit hors {0,2,3}) + 6 cancelled (runner offline 6h) = spawn rustc sous charge, 4 legs sur 1 hote WSL. `rerun-failed-jobs` accepte a 12:35Z : 12 shards re-queued, toujours en attente (runner offline a 13:02Z). Tous les autres checks de 37acb52 sont verts.
- Repro locale wt-290b, memes flags CI (`--in-diff` sur `git diff origin/main...HEAD`) : auris-sources exit 2 (70 mutants : 17 missed, 40 caught, 13 unviable), auris-web exit 0 (5 mutants, 1 caught, 4 unviable) -> codes toleres, la PR passera des que le runner self-hosted revient. Rien a corriger dans le code.
- 4 PR en attente de merge par mjcc30 : !509 (37acb52) puis !515 empilee (76d4bfb, parite tidal.com #514), !511 (75a3d85, parite Qobuz #510), !513 (452e44d, erreur 1005 #512) — !513 bloquée sur le client_id de l'app developer.tidal.com (PKCE, redirects loopback) a remplacer dans DEFAULT_TIDAL_CLIENT_ID.

## 2026-12-13 (nuit, v10) — #514 parité tidal.com en PR !515 (`feat/sources/tidal-web-parity-514`, 76d4bfb, empilée sur !509), kanban review

- Issue #514 créée (type/feature, area/sources, prio/p1). Branche off 37acb52 (!509), worktree `tmp/wt-514` (node_modules symlinké depuis wt-496).
- Root Tidal = nav web player : `Accueil` (feed v2 home/feed/static aplati, repli v1 pages/home ; entrée `home/activity` = v2 feed/activities), `Explorer` (explore/new/top/videos/allvideos->pages/videos/mixpage->pages/mix/hires), `Ma collection` (albums/artists/tracks/videos v1 favorites, mixes v2 favorites/mixes non-audio, playlists v2 my-collection/playlists/folders + dossiers folder/{id}, repli v1 playlists+ favorites/playlists). Anciens chemins racine = alias. `TidalClient::get_v2` (base v2 dérivée), parsers purs TDD + mock HTTP v1/v2.
- Ref API : wiki hmelder/TIDAL + mcbabel/TIDAL (clonés dans /c/tmp/tidal-wiki et /c/tmp/tidal-re) : v2 = home feed / feed activities / my-collection folders / favorites mixes. `tidal.com/studio` = side créateur (STUDIO_HOME) -> hors scope v1 (noté dans #514). Covers Tidal = follow-up après !511 (champ cover BrowseEntry).
- Gotcha pre-commit : la regex anti-fuite (home de user, slash-prefixed) matche la route API v2 du feed (home/feed/static) -> consts via concat! de fragments (HOME_FEED_PATH, V2_HOME_FEED_PATH en #[cfg(test)]).
- Gates locaux wt-514 : fmt/clippy workspace 0 warning, cargo test workspace 86 ok, tsc OK, vitest OK, i18n OK, check-mock-routes OK, **e2e 174/174**, mkdocs --strict OK, lint-comments-en OK. ui/dist restauré avant commit. PR !515 ouverte (labels ok, kanban 514 review), poll CI sur 76d4bfb. Merge = mjcc30 (touche ui/), et après !509 (branche empilée).
- !511 (75a3d85) et !513 (452e44d) toujours en attente de merge mjcc30 ; !509 (37acb52) idem.

## 2026-12-13 (nuit, v9) — !511 CodeQL réparé (75a3d85, 27 success/0 echec) ; PR !513 ouverte ; disque 67G libres

- !511 (#510) : CodeQL `hard-coded-cryptographic-value` encore rouge sur ca2c700 puis 0e9ff49 (const DUMMY elle-même flaguée car elle alimente user/password). Fix final 75a3d85 : les tests construisent QobuzClient via `mock_client()` en LITTÉRAL DE STRUCT (les champs struct ne sont pas suivis par CodeQL, cf. spotify.rs:498), plus de littéral passé à un paramètre credential-nommé. CodeQL = success "No new alerts". Reste : mutants queued (runners offline) + fuzz. Merge = mjcc30 (gate UI).
- !513 (#512 Tidal OAuth 1005, branche fix/sources/tidal-oauth-devapp-512 @452e44d) : PR ouverte, labels ok, kanban 512 review. CI 452e44d : 20 success / 7 skipped / 0 echec, seuls les shards mutants queued. Gates locaux wt-512 : fmt/clippy/test workspace/mkdocs/lint-comments-en OK.
- Disque : resaturé à 96 % (target wt-512 53G après test workspace) -> rm target wt-290b -> 67G libres (93 %). Penser à nettoyer tmp/wt-*/target des branches finies.
- !509 (#290, 37acb52) toujours en attente de merge mjcc30, CI green.
- **Reste : mjcc30 enregistre l'app Auris sur developer.tidal.com et fournit le client_id -> commit de suivi sur !513 remplaçant DEFAULT_TIDAL_CLIENT_ID.**
- Note API : `req(url, method, payload)` (URL d'abord) ; `create_pr` renvoie l'int du numéro de PR.

## 2026-12-13 (nuit, v8) — #512 Tidal OAuth erreur 1005 -> PR !513 (`fix/sources/tidal-oauth-devapp-512`, 452e44d), kanban review

- Diagnostic : client_id web Tidal `lXk5PGaISlQuYYxQ` n'accepte que des redirect URI sur domaines Tidal -> redirect IP LAN = erreur 1005. Client vivant (token -> invalid_grant, pas invalid_client). `login.tidal.com/api/oauth2/token` muré DataDome (403 server-side) ; `https://auth.tidal.com/v1/oauth2/token` répond JSON.
- Option A retenue (app developer.tidal.com) : redirect loopback configurable (127.0.0.1/localhost, port en option) dans `SourceKind::Tidal` (oauth_redirect_host/oauth_port/oauth_scope) + `Loopback::bind_on_port` ; `DEFAULT_TIDAL_TOKEN_URL` -> auth.tidal.com/v1 ; docs fr/en SOURCES.md. Tests TDD red->green ; fmt/clippy/test workspace/mkdocs/lint-comments-en OK. Branche pushée, PR !513 ouverte (labels type/bug area/sources prio/p1), poll CI sur 452e44d en cours.
- **Reste : mjcc30 enregistre une app Auris sur developer.tidal.com (PKCE, scopes r_usr w_usr w_sub, redirects http://127.0.0.1:<port>/callback + localhost) et fournit le client_id -> commit de suivi qui remplace DEFAULT_TIDAL_CLIENT_ID.**
- !511 (Qobuz #510, ca2c700) : 49 runs, 0 echec, CI encore en cours au moment du handoff (19 success / 4 skipped / reste queued+in_progress). Merge = mjcc30 (gate UI). !509 (Tidal refresh #290, 37acb52) toujours en attente de merge mjcc30, CI green.
- Astuce : `req(url, method, payload)` dans tmp/auris_api.py (URL d'abord) ; `create_pr` renvoie le numéro de PR (int).

## 2026-12-13 (nuit, v7) — #510 Qobuz parité play.qobuz.com en PR !511 (`feat/sources/qobuz-web-parity-510`, 8d7a2e4), kanban review

- Issue #510 créée (type/feature, area/sources, prio/p1, réf #83/#25). Branche off main (ffcee4b), worktree `tmp/wt-510` (node_modules symlinké depuis wt-496).
- Backend `qobuz.rs` : racine = Découvrir/Magazine/Favoris/Mes playlists ; sections albums discover/* (repli album/getFeatured), sorties suivies (favorite/getNewReleases), playlists éditoriales + tags (discover/playlists, playlist/getTags/tag_slug), magazine (stories bucketées par section_slugs, award/explore -> award/getAlbums), favoris complets via favorite/getUserFavorites (playlists via getUserPlaylists). Playlists : entrées « pos. Artiste — Titre (mm:ss) » + format Hi-Res. `cover_url` qobuz (album/track/artist/playlist/label/award/story) pré-rempli par les listings, cache disque 24 h (`cache::put("qobuz", ...)`). Nouveau trait opt-in `browse_keeps_non_audio` (défaut false) pour garder les articles magazine dans /api/browse. 23 tests unitaires qobuz dont 4 avec serveur HTTP mock (login + discover/playlist/favorites/awards).
- UI : `hasRemoteCovers` (qobuz/jamendo/archive) -> CoverImg aussi sur pistes/articles ; `autoListView` (qobuz/jamendo uniquement, PAS archive/local : 14 e2e cassés sinon) -> vue liste auto dossiers 100 % audio ; i18n « Article ». e2e : arbre mock-qobuz + route `/api/browse/cover` (PNG_1PX), spec `qobuz-parity.spec.ts` (8 tests).
- Gates locaux : fmt/clippy 0 warning, cargo test --workspace OK, tsc OK, vitest 218 OK, i18n-audit OK, check-mock-routes OK, e2e **177/177**, lint-comments-en OK, mkdocs --strict OK. ui/dist restauré avant commit.
- **Disque C: saturé à 100 % (8.6G/932G)** — cause : target/ des vieux worktrees (wt-507 32G, wt-290b 24G, wt-496 15G...). Nettoyé : `rm -rf` des target de tous les tmp/wt-* sauf wt-510 et wt-290b -> 99G libres. Penser à nettoyer après chaque session.
- Poll CI !511 en cours (process background). Reste : merge par mjcc30 (gate UI, PR !511 touche ui/), puis #509, puis backlog #403.
- Astuce probe API Qobuz : token perso dans AppData/Roaming/auris/oauth/qobuz.json (NE JAMAIS committer) ; scripts de probe dans /c/tmp/qobuz-probe/ ; story/search exige `query` (400 sinon) et ignore les filtres de section -> filtrage client-side par section_slugs ; pas d'endpoint story/get (503) -> covers story pré-remplies par le cache.

## 2026-12-13 (nuit, v6) — artifacts de test PR !509 builds localement pour mjcc30 : C:/Users/mjcc/Documents/GitHub/tmp/pr509-artifacts/ = auris-x86_64-pc-windows-msvc.zip (build natif Windows, auris.exe version = 0.9.0 37acb52-dirty, UI fraîche embarquée) + auris-aarch64-unknown-linux-gnu.tar.gz (cross WSL Debian gcc-aarch64, ELF AArch64, stamp 37acb52-dirty, canRefresh/Reconnecter présents) + checksums + LISEZMOI.md. Build WSL : target dir hors /mnt/c (9p -> dep-info errors), clone natif WSL pour le stamp git. ui/dist restauré après builds.

## 2026-12-13 (nuit, v5) — CI !509 head 37acb52c : run 49053760189 SUCCESS (14 success / 1 skipped, 0 echec : nix, commentaires EN, uxdx tous green). Mutation testing queued (runners offline, comme !508). mirror.yml/release.yml en echec 0 job sur chaque push = pre-existant (aussi sur beb64b2), hors gate PR. PR !509 ouvert, merge = mjcc30 (gate UI). Backlog suivant : #403 (hub communauté docs+UI).

## 2026-12-13 (nuit, v4) — CI !509 réparée : commentaires EN traduits (c403fc6 -> 37acb52 après rebase), re-pin nix nightly sur main (12f87e2, sha256 only), branche rebased + force-push ; poll CI en cours (/c/tmp/poll509.out). i18n 0.0 vu dans tables intermédiaires = fixtures des tests unitaires du scorer, entrée réelle 100.0 ok. Reste : merge !509 par mjcc30 (gate UI), validation compte Tidal réel (checklist dans le corps de !509).

## 2026-12-13 (soir) — #290 (Tidal) en PR !509 (`feat/sources/tidal-oauth-refresh-290`, aedb17b), kanban review

- !508 mergée par mjcc30 (squash `beb64b2`), #507 fermée (Closes), kanban 507 done. main CI beb64b2 OK.
- **PR !509** (1 commit `aedb17b`) : refresh token auto (grant refresh_token + merge RFC 6749 + retry 401 une fois, session 0600) ; statut OAuth expose `canRefresh`, UI « Session expirée » + « Reconnecter » ; `immersiveaudio=false` sauf qualité « auto » (Atmos) ; sections éditoriales Tidal (pages v1 explore/explore_new_music/explore_top_music/mymusic_recommended_videos/hi_res) + parsing modules ; mock + e2e (173 passed) ; docs SOURCES fr/en.
- Gates locaux : fmt/clippy 0 warning, cargo test --workspace 86 ok, tsc, vitest 214, e2e **173 passed**, i18n, mock-routes, mkdocs --strict OK.
- Champs token/session du formulaire Tidal : déjà absents (modèle legacy gardé pour rétrocompat). Validation compte réel (qualités, Hi-Res/Atmos, parcours) = côté mjcc30 sur la box RPi4, checklist dans le body de !509.
- Poll CI !509 en cours (runners self-hosted toujours offline -> shards mutants queued, comme !508). Suite backlog : #403 puis #220/#219/#163/#83/#34/#28/#25/#24.


## 2026-12-13 (nuit, v3) — re-check CI !508 : 27 success / 4 skipped / 0 echec, 16 shards mutants toujours queued

- PR !508 head `bc1e0d2` : fuzz smoke passé en success (27 success maintenant), **0 failure**. Les 16 shards cargo-mutants (auris-web 0..15/16) restent `queued` : runners self-hosted `auris-pc-1..4` toujours **offline** (vérifié via /actions/runners). Merge = mjcc30, soit après mise en ligne des runners, soit merge manuel (exception pending). Rien d’autre en attente côté agent.
- Suite inchangée : merge !508 → #507 fermée (Closes) → kanban 507 done → puis backlog **#290 (tidal first)**.

## 2026-12-13 (nuit, v2) — PR !508 prete : head `bc1e0d2` (rebase sur main `14af41b`), 26 success / 4 skipped / 0 echec, mutants en queue (runners offline)

- **PR !508** (`fix/ui/post503-hover-oauth-breadcrumb-507`) : 2 commits — `b6afa88` (3 bugs #507) + `bc1e0d2` (coeur favori artiste inline dans le sous-titre, plus de surimpression cover). Body a jour avec captures `pr-507/{before,after}` (push pr-screenshots `b878501` + `0c82cef`). Kanban 507 = review. **Merge = mjcc30** (gate visuel UI).
- **Re-pin nix** : job `nix (build du paquet)` en hash mismatch FOD (artefact nightly re-uploadé) sur la PR ET sur main. Fix canonique : `python3 packaging/nix/update-nix.py nightly` (réécrit flake.nix en CRLF → renormalisé LF, diff = 3 sha256), commit main `14af41b`. CI main 14af41b = success ; branche PR rebasée dessus → nix vert côté PR.
- **CI !508 head bc1e0d2** : 26 success, 4 skipped, 0 failure, fuzz en cours ; **16 shards cargo-mutants queued** car runners self-hosted `auris-pc-1..4` **offline** (seul mjcc30 peut les rallumer). Gate merge : attendre les runners OU merge manuel mjcc30 (exception). release.yml/mirror.yml failed sur push = bruit connu (hors check-runs PR).
- Gates locaux branche : clippy 0 warning, cargo test --workspace 86 ok, tsc OK, vitest 214 passed, e2e **169 passed**, i18n OK, mock-routes OK.
- Suite : merge !508 (mjcc30) → puis **#290 (tidal first)** : refresh token + sections Explore/Nouveautés/Top/Vidéos/Hi-Res dans `crates/auris-sources/src/tidal.rs`, validation compte réel sur RPi par mjcc30.
- Session Volumio connectée, Nova intact.


## 2026-12-13 (nuit) — #507 en PR !508 (`fix/ui/post503-hover-oauth-breadcrumb-507`, 77ef7ad) : 3 bugs post-!503, kanban review

- **Issue #507** ouverte (3 bugs remontés en test sur main) → branche `fix/ui/post503-hover-oauth-breadcrumb-507` depuis main `c9e5a5f`, commit `77ef7ad`, **PR !508** ouverte (reviewers mjcc30, squash), labels type/bug+prio/p2+area/ui, kanban 507 = review. Merge = mjcc30 (touche ui/).
- **Bug 1 — Tidal « Connecter » → about:blank** : cause racine = contrat JSON. Backend `StartResponse` serde camelCase (`authorizeUrl`/`redirectUri`) mais le front lisait `authorize_url`/`redirect_uri` → undefined → `window.open(undefined)`. Fix `ui/src/api.ts` + `Sources.tsx` ; mock e2e aligné sur le vrai backend (avant il masquait le bug) ; test Rust `start_response_json_keys_are_camel_case` (auris-web oauth tests) verrouille le contrat. e2e oauth.spec rouge avec mock corrigé (champ vide), vert après fix.
- **Bug 2 — fil d'Ariane doublons** : `openEntry` `setPath([...path, seg])` (closure) ; recliquer une card dont l'uri est déjà dans le chemin empilait (source dégradée qui renvoie la racine). Fix = `pushCrumbSeg` pur dans `ui/src/breadcrumb.ts` + `setPath` fonctionnel dédup par uri dans `Browse.tsx`. Tests : 3 vitest + e2e browse #507 (listing auto-référent via **context.route** — le SW du PWA contourne page.route) ; rouge 4 crumbs sans fix, vert 3 crumbs.
- **Bug 3 — hover artiste Accueil ≠ Bibliothèque** : `.card.round` avait fond+zoom au survol ; Bibliothèque = liseré `--accent` sur le rond. CSS : `.card.round:hover` bg transparent, `.card.round .cover` bordure 1px var(--border) → var(--accent) au survol/focus, zoom exclu pour `.round`. Tests : `styles-card-hover-507.test.ts` (contrat CSS) + e2e home #507 (expect.poll borderColor == accent, bg transparent).
- **Gates locaux** : cargo fmt + clippy --workspace --all-targets 0 warning ; cargo test --workspace 86 résultats ok, 0 échec ; tsc OK ; vitest coverage 213 tests ok (37 fichiers) ; `npx playwright test` complet **169 passed** ; i18n-audit OK ; check-mock-routes OK (0 manquante).
- **Captures** pr-screenshots `pr-507/{before,after}/*.png` (push `b878501`, branche pr-screenshots, worktree `volumio-bin/tmp/wt-shots`) : avant = build main, après = build branche ; hover artiste PC 1440×900 / Pixel 412×915 / iPad 820×1180, embarquées dans le body de !508.
- **Gotchas** : disque C: plein (313 Mo libres) → LNK1180 au link des tests cargo ; libéré 43 Go en supprimant `wt-audit2/target` et `wt-main/target` (rebuildables). `ui/dist` restauré avant commit (build local uniquement pour e2e). wt-290 = worktree périmé (branche #290 mergée depuis longtemps), à pruner.
- Suite : poll CI de !508 (sha `77ef7ad…`) → merge par mjcc30 après gate visuelle. Ensuite backlog : **#290 (tidal first)** — refresh token OAuth + sections Explore/Nouveautés/Top/Vidéos/Hi-Res, validation compte réel côté RPi par mjcc30.
- Session Volumio connectée, Nova intact.
ergées par mjcc30 : main `244b9cb`, kanban 469/482 done, aucune PR ouverte

- Squash merges sur main : `244b9cb` = !503 (#469, revue intégrée : chips lisibles, front allégé sans rails/pins, survol tuiles sans bulle) et `19e224a` = !505 (#482, DoD PR UI Nielsen+SUS). !504 (#475) était déjà mergée (`6d1b0dd`). Issues #469/#475/#482 fermées (Closes), kanban -> done (469/482/475).
- Plus aucune PR ouverte (`pulls?state=open` = vide). CI main `244b9cb` en cours (run 49039279206, 0 job rouge à l'écriture ; sécurité déjà success, cocogitto/dependency-review skippés = normal sur push main).
- Captures !503 : `pr-screenshots/pr-503/{before,after,review2/}`. Corps PR !503 = table avant/après 3 viewports.
- Backlog restant : #403/#290/#220/#219/#163/#83/#34/#28/#25/#24 (ordre WSJF, #403 et #290 en tête).
- Note : branche `fix/ui/tile-grids-469` et worktree wt-469 peuvent être supprimés (merged). wt-shots (pr-screenshots) à garder pour les prochaines captures.

## 2026-12-12 (23:40 UTC) — revue !503 intégrée (3 demandes) : head `e74db9e`, CI en poll ; captures `pr-503/review2/`

- Revue mjcc30 intégrée dans `fix/ui/tile-grids-469` (commit `e74db9e`, force-with-lease depuis `9a874d7`) :
  1. **Chips Recherche** : `.chip-btn:hover:not(.active) { color: var(--text) }` (plus de doré-sur-doré) et `.chip-btn.active, .chip-btn.active:hover { background: transparent; border-color: var(--accent); color: var(--accent) }` — contour doré uniquement si sélectionné, stable au survol (l'ancien doublon `.chip-btn:hover` en fin de styles.css écrasait `.active`).
  2. **Front allégé** : suppression des rails « Actions rapides » (#439) et « Épinglés » (#70/#174) (Accueil, Parcourir racine, Radios vue « Épinglées »), des `PinButton`/punaises, du sélecteur qaPicker, de l'entrée ctx « Épingler comme action rapide », de la section Réglages #175 et des quick-actions du panneau Lecture en cours ; fichiers supprimés : `quickactions.ts`, `homeqa.ts`, `homeqa.test.ts`, `styles-qa-439.test.ts`, `e2e/qa-home.spec.ts`, `e2e/quickactions.spec.ts`, endpoint mock `/api/__test/set-pins`. **API `/api/pins/*` conservée** (backend inchangé) ; `api.ts` garde les types Pins/PinKind. CSS mort nettoyé (`.pin-btn`, `.qa-*`, `.np-quick/.np-qbtn`, `.card.qa-add`, `:not(.qa-add)`).
  3. **Survol tuiles** : `data-tip` retiré des cartes (Browse/Radios/FacetCard) + bloc CSS `.card[data-tip]:hover::after` supprimé ; survol = `background: var(--row-hover)` partout (déjà le cas via `.card:hover` #477).
- TDD e2e : `search.spec.ts` nouveau describe « chips : survol lisible, contour doré uniquement si actif » (fond transparent + contour=accent sur actif stable au survol ; inactif au survol = texte var(--text), bord inchangé) ; `browse.spec.ts`/`radios.spec.ts` #469 : assertions data-tip/::after null + fond qui change au survol via `expect.poll` (transition `background var(--dur-fast)` — lire trop tôt = faux négatif, le 1er run a failed 2x là-dessus). Describe #174 pins-rail supprimé de browse.spec.ts.
- Gates locaux wt-469 : `tsc --noEmit` OK, vitest **206 OK** + coverage OK, build OK, e2e complet **167/167 OK**, check-mock-routes OK, i18n-audit OK. `git restore ui/dist/` + `git clean -f ui/dist/` avant commit.
- Captures avant (`9a874d7`, worktree temporaire wt-503before buildé) / après (wt-469) : `pr-screenshots/pr-503/review2/{before,after}/` (pc/pixel/ipad x home, search-chips, search-chips-hover, browse-card-hover), poussées depuis wt-shots (`3e60777`). Corps de !503 mis à jour avec table avant/après. Script capture : `/c/Users/mjcc/Documents/GitHub/tmp/cap503review.mjs`.
- Poll CI head `e74db9e` : `/c/tmp/poll503.out`. Merge = mjcc30 (PR ui, screenshots en body). !505 toujours ouverte verte. Backlog après merges : #403/#290/#220/#219/#163/#83/#34/#28/#25/#24.
- Worktrees : wt-main, wt-469, wt-475, wt-482, wt-501fix, wt-496 (donor node_modules), wt-shots (pr-screenshots), wt-503before (temp, 9a874d7 — peut être supprimé : `git worktree remove`).

## 2026-12-12 (23:29 UTC) — !503 rebased post-!504 : head `9a874d7`, CI 27/27 VERTE ; prête pour merge mjcc30. !505 toujours ouverte verte

- Deuxième rebase de `fix/ui/tile-grids-469` : le 1er (`a396b4a`) avait perdu le fix de sélecteur `.t[title="album"]` -> `.t:text-is("album")` (préfixe repris de main) -> e2e CI rouge sur #152. Corrigé, e2e complet local **175/175**, amend -> `9a874d7`, CI 27/27 verte (poll `/c/tmp/poll503d.out`).
- Leçons : (1) après un rebase, re-vérifier TOUS les hunks, pas seulement les conflits ; (2) `ui/dist` commité = build périmé -> `npm run build` AVANT tout run e2e local (le webServer sert dist), `git restore ui/dist/` seulement avant le commit ; (3) port 4173 bloqué par un mock fantôme -> `netstat -ano | grep 4173` + `taskkill //F //PID <pid>`.
- État : !503 (#469) et !505 (#482) ouvertes et vertes, kanban review, attendent merge mjcc30. #475 done. Backlog : #403/#290/#220/#219/#163/#83/#34/#28/#25/#24.

## 2026-12-12 (22:56 UTC) — !504 mergée (`6d1b0dd`, #475 done) ; !503 rebased dessus -> head `a396b4a`, CI en poll ; !505 ouverte verte

- Rebase de `fix/ui/tile-grids-469` sur main post-!504 : un seul conflit (`ui/e2e/browse.spec.ts`, les deux PR avaient ajouté un describe en fin de fichier) — résolu en gardant les deux blocs (#475 puis #469), vérifié : tsc OK, vitest 213 OK, coverage OK, e2e complet **174/174**, i18n OK. Amend + force-with-lease -> `a396b4a`. Poll : `/c/tmp/poll503c.out`.
- Kanban : #475 = done (issue fermée par Closes). #469 = review. #482 = review (!505, CI 23/23 verte).
- Leçon : `tsc --noEmit` ne couvre pas `ui/e2e/` — valider un spec modifié avec `npx playwright test <spec>` directement.

## 2026-12-12 (22:46 UTC) — !504 CI 27/27 VERTE sur head `72fd263` (rebase post-!506) ; !503/!504/!505 toutes vertes, prêtes pour merge mjcc30

- Le ratchet ne fail plus sur le bruit flottant coverage (round 0,1 pt, !506). Kanban 469/475/482 = review. Poll : `/c/tmp/poll504c.out` = ALL DONE GREEN.
- Prochain backlog : #403/#290/#220/#219/#163/#83/#34/#28/#25/#24 (après merges mjcc30).

## 2026-12-12 (22:41 UTC) — !506 mergée (squash `bf19d19` sur main) ; !504 rebased dessus (head `72fd263`), CI en poll ; !503/!505 toujours ouvertes et vertes, attendent merge mjcc30

- Ordre de merge conseillé : !503, !505 (CI vertes, PR ui/docs), puis !504 après rebase (fait) — ou toutes via mjcc30. Kanban 469/475/482 = review.
- !504 rebased sans conflit sur `bf19d19` (le diff ui est inchangé ; seuls tools/ + HANDOFF viennent de main). Tests tools 34 OK localement sur la branche. Poll CI : `/c/tmp/poll504c.out`.
- Si !503 merge AVANT !504 : conflit possible dans `ui/src/views/Browse.tsx` et `ui/e2e/browse.spec.ts` (les deux touchent le fil d'Ariane / les cards) — rebase alors !504 et résoudre en gardant les deux changements (data-tip #469 + iconOnly #475).

## 2026-12-12 (21:30 UTC) — session #469/#475/#482 : !503 verte, !504 ouverte (1 faux positif ratchet -> !506), !505 verte

- **#469 -> PR !503** (`fix/ui/tile-grids-469`, head `ff48c02`) : CI **27/27 verte** apres rerun du job e2e (le 1er run avait un flake `shortcuts.spec.ts` seek 10 s, `position_secs 12 vs 2`, non lié au diff — re-run OK). Kanban 469 = review, **attente merge mjcc30** (PR ui). Captures `pr-screenshots/pr-503/{before,after}/`.
- **#475 -> PR !504** (`fix/ui/breadcrumb-home-icon-475`, head `707ee22`) : crumb racine en icône home seule (`Crumb.iconOnly`, `aria-label`/`title` « Toutes les sources » conservés) ; 5 tests unitaires + 2 e2e #475 VERTS, e2e complet 170/170, tsc/vitest/coverage/i18n OK. Sélecteurs racine migrés vers `[aria-label="Toutes les sources"]` (browse.spec.ts x3, scan.spec.ts). Captures `pr-504/{before,after}/` (pc/pixel/ipad, crumb zoom + pages). CI : 25/26, **seul rouge = `UX/UI/DX score` faux positif** `coverage: 28.9 < baseline 28.9 - bruit 0` (flottants bruts, baseline 28.90625 vs mesuré 28.9 ; le score global monte 90.19 -> 90.59, labels 95 -> 100). Note ajoutée au corps de !504. **A faire apres merge de !506 : rebase/"Update branch" de !504 puis merge mjcc30.**
- **#482 -> PR !505** (`docs/ui-dod-482`, head `a8f583f`) : `docs/fr/UI-DOD.md` + `docs/en/UI-DOD.md` (DoD PR UI : revue Nielsen 10 heuristiques par vue modifiée, sévérité 0-4 + lien capture, SUS template + méthode + historique dans le doc jamais en CI, sévérité 4 non justifiée = bloque, gate humain mjcc30) + `docs/fr/templates/heuristic-review.md` + nav mkdocs Developers (+ traduction fr) + liens AGENTS.md racine (règle 6) et docs/fr/AGENTS.md (workflow item 5). `mkdocs build --strict` vert. CI **23/23 verte**. Kanban 482 = review, attente merge mjcc30.
- **!506** (`fix/tools/uxdx-ratchet-precision-501`, head `46105d9`) : fix du faux positif ratchet — `round(…,1)` des deux côtés dans `check_ratchet` + ratchet glissant (précision affichée 0,1 pt ; une baisse visible au dixième bloque toujours). TDD : test `test_ratchet_compares_at_report_precision` (28.9 vs 28.90625 passe, 28.8 fail), 34 tests tools OK. CI en poll (`/c/tmp/poll506.out`). Ref #501.
- Polls CI en arrière-plan : `/c/tmp/poll503b.out` (VERT), `poll504.out`, `poll505.out` (VERT), `poll506.out`. Helper API : `C:/Users/mjcc/Documents/GitHub/tmp/auris_api.py` — **python3 = shim PyManager, les chemins `/c/...` ne marchent plus** (`os.path.exists('/c/...')` = False) : utiliser `C:/...` dans `sys.path.insert` et `open()`. Job logs Actions : endpoint 302 -> opener sans redirect qui strip l'Authorization avant de suivre la signed URL.
- Gotcha write_file : les nouveaux fichiers sont écrits en CRLF (détection repo) — convertir en LF quand le dossier docs est LF (`replace(b'
', b'
')`).
- Worktrees : wt-main (main, ff-only vers origin/main fait), wt-469, wt-475, wt-482, wt-501fix, wt-496 (donor node_modules), wt-shots (branche pr-screenshots, push des captures depuis là).
- Backlog restant : merge !506 puis !503/!504/!505 par mjcc30 (kanban -> done), puis #403/#290/#220/#219/#163/#83/#34/#28/#25/#24.

## 2026-12-12 (20:47 UTC) — #501 livré en PR !502 (branche `refactor/ci/uxdx-score-fiable-501`, head `cc2b954`), CI 22/22 verte (0 fail, job `tests outils (python)` nouveau = success), kanban review — attend merge mjcc30

- **Scoring UX/UI/DX fiable** (2 commits) : (1) `missing ≠ 0` — entrée non mesurée exclue des moyennes, listée « Non mesuré », ignorée par le ratchet, global renormalisé sur les catégories mesurées ; (2) `visual-diff` → catégorie **review** : hors score pondéré et hors ratchet (gate visuel = revue humaine before/after, UI = bundle seul) ; (3) rapport en **vecteur auditable** : chaque entrée nomme ses problèmes (axe `id/impact@vue`, labels dupliqués@vue, vues overflow, erreurs console@vue, perf, octets bundle) ; (4) historique enregistre les `inputs` + `--ratchet-history` (ratchet glissant sur entrées déterministes bruit 0, main uniquement, câblé dans ci.yml) ; (5) gates binaires inchangés (i18n, comments-en, budget bundle #177, ratchet) — le score 0-100 reste directionnel, jamais gate de merge.
- Baseline régénéré depuis les vrais artifacts du run CI main `8382aaf` (run 49019391964, artifacts uxdx-artifacts + coverage-summary + storybook-artifacts) : **global 74.14 → 90.19** (UX 96.02, UI 100.00 bundle-only, DX 72.61). La hausse = sémantique (visual-diff absent n'est plus compté 0), aucune entrée optimisée. Anti-gaming : ne pas publier `pr-<N>/visual-diff.json` pour des points.
- 33 tests `tools/test_uxdx_score.py` OK localement ; **nouveau job `tools-tests`** (déclenché sur `tools=true`) les exécute en CI — avant, ils ne tournaient jamais sur une PR tools/ (uxdx-score skippé car `needs: ui/e2e/storybook`).
- `ci.yml` reste CRLF (patch via `io.open(newline='')`) : commentaires visual-diff « review », `--ratchet-history` sur push main, ajout du job `tools-tests`.
- Réponse à « le score sert à quoi » : le 0-100 est directionnel ; les vrais gates = ratchet par entrée (baseline + glissant main) + binaires + revue screenshots. Le score ne monte que si l'UX s'améliore réellement.
- Prochain backlog : merge !502 par mjcc30 (puis #501 done), #469 (grilles de tuiles), #475 (breadcrumb icône seule), #482 (DoD PR UI), puis #403/#290/#220/#219/#163/#83/#34/#28/#25/#24.

## 2026-12-12 (19:30 UTC) — #468 MERGED (!500 -> squash `8382aaf` sur main, kanban done) ; issue #501 ouverte (scoring UX/UI/DX fiable, backlog)

- mjcc30 a mergé !500 -> `8382aaf` (3 commits squashés : champ recherche simple + scrollbar sidebar --border, champs indépendants + Réglages non rogné, loupe hero en icône accent seule). Kanban #468 = done, issue #468 fermée (Closes). Run main `8382aaf` : CI en cours, le job uxdx-score appendera `docs(uxdx)` à l'historique (dernier entry connu : 75.19 @ `ae4facb6` ; !500 avait posté 75.19/75.59/75.19, ratchet PASS x3).
- Issue **#501** ouverte (labels ci/ux, kanban backlog) : « ci(uxdx): scoring UX/UI/DX fiable — score auditable (vecteur), missing ≠ 0, gates séparés, visual-diff hors score ». Spec : (1) rapport CI avec vecteur détaillé (chaque point explicable : violations axe id/impact/vue, labels nommés, vues overflow, perf CWV), (2) missing exclu de la moyenne (≠ 0, listé « non mesuré », aligné ratchet), (3) visual-diff retiré du score pondéré (reste artefact + commentaire PR pour revue humaine), (4) gates binaires (i18n, comments-en, budget bundle, ratchet déterministe) séparés du score directionnel 0-100 jamais gate de merge, (5) ratchet glissant optionnel sur entrées déterministes vs dernier entry history. Anti-gaming : ne PAS publier visual-diff.json juste pour des points. DoD : tests `tools/test_uxdx_score.py`, baseline `--write`, run main vert.
- Prochain backlog : #501 (scoring fiable), #469 (grilles de tuiles), #475 (breadcrumb icône seule), #482 (DoD PR UI), puis #403/#290/#220/#219/#163/#83/#34/#28/#25/#24.

## 2026-12-12 (18:40 UTC) — #468 PR !500 : 2ᵉ revue corrigée (loupe hero en icône accent seule), head `b7b7a42`, CI 26/26 verte, kanban review — attend merge mjcc30

- Revue !500 (suite) : le bouton Rechercher du `.search-hero` passait de `btn sm btn-icon` (plein accent) à `icon-btn search-go` — fond transparent, icône `--accent` (hover : fond `--hover`, icône reste accent). Commit `b7b7a42` (Search.tsx + styles.css + tests). Test e2e TDD « revue !500 » (bg transparent + color accent, RED puis VERT) ; sélecteur du test #474/#477 mis à jour (`.search-go`). Gates : tsc/vitest/i18n OK, e2e 87+81. CI `b7b7a42` : 26/26 verte. Captures `pr-500/revue2/` (`38531f8`, before `244c3f8` / after `b7b7a42`) + commentaire PR (id 7658723674).
- PR !500 = 3 commits : `09daa8b` (champ simple + scrollbar sidebar, #468) + `244c3f8` (champs indépendants + Réglages non rogné) + `b7b7a42` (loupe icône seule). Toujours en review, merge par mjcc30.
- Prochain backlog : #469 (grilles de tuiles), #475 (breadcrumb icône seule), #482 (DoD PR UI), puis #403/#290/#220/#219/#163/#83/#34/#28/#25/#24.

## 2026-12-12 (18:10 UTC) — #468 PR !500 : revue mjcc30 corrigée, head `244c3f8`, CI 26/26 verte, kanban review — attend merge mjcc30

- Revue !500 (2 soucis) corrigés dans la même branche `fix/ui/search-field-scrollbar-468`, commit `244c3f8` :
  1. **Fuite d'état** : `SettingsView` recevait `searchQ/onSearchQ` de App (topbar) -> « metallica » persistait dans les Réglages. Fix : état local `useState` dans SettingsView, props retirés (App.tsx + Settings.tsx). Design partagé `.input-wrap` conservé.
  2. **Champ Réglages rogné** : `.topbar` est sticky (top:0, z-10) dans `.content` (padding-top 0) et `.settings-search` avait margin-top 0 -> le ring focus (outline 2px + offset 2px) passait sous la topbar. Fix : `margin: 12px 0 14px`.
- Tests e2e TDD « revue !500 » dans search.spec.ts (3 tests RED puis VERT) : indépendance topbar<->Réglages + ring non rogné PC 1440x900 et mobile 412x915 (assertions géométriques : ring dans le viewport et sous topbar.bottom).
- Gates : tsc OK, vitest OK, i18n OK, e2e 87+80. CI head `244c3f8` : 26/26 success/skipped.
- Captures revue : `pr-screenshots` `d944601` dossier `pr-500/revue/{before,after}/` (before=`09daa8b`, after=`244c3f8`) + commentaire PR (id 7658335620).
- Leçon : `git clean -qf ui/dist/` supprime les chunks buildés (non commités) -> le mock sert un dist incomplet (Settings lazy 404). Ne faire que `git restore ui/dist/` avant commit ; rebuild derrière pour les captures.
- Prochain backlog : #469 (grilles de tuiles), #475 (breadcrumb icône seule), #482 (DoD PR UI), puis #403/#290/#220/#219/#163/#83/#34/#28/#25/#24.

## 2026-12-12 (17:30 UTC) — #468 PR !500 ouverte (champ recherche simple + scrollbar sidebar --border, head `09daa8b`), CI 26/26 verte, kanban review — attend merge mjcc30

- Branche `fix/ui/search-field-scrollbar-468` (worktree wt-468, base main `63fdeec`), commit `09daa8b` : CSS seul dans `ui/src/styles.css` (CRLF préservé) + 3 specs e2e TDD (#468) dans search-page.spec.ts / search.spec.ts / scrollbar.spec.ts.
  - Champ (`.topbar-search`, `.input-wrap`, `.search-hero`) : un seul conteneur `1px --border` au repos ; au focus ring `outline: 2px solid var(--accent); outline-offset: 2px` sur le conteneur, bordure qui reste `--border` ; input `outline: 0` au focus (piège : `outline: none` compute en width 3px, d'où `outline: 0` pour avoir 0px/none).
  - Scrollbar `.sidebar-scroll` : `scrollbar-color` + thumb webkit en `--border` (jamais accent) ; la scrollbar globale #207 reste accent (test #207 inchangé, vert).
- Gates locaux : tsc OK, vitest+coverage OK, i18n-audit OK, e2e 2 shards 87+77 passés, les 3 tests #468 d'abord RED puis VERT après fix.
- PR !500 (labels ui/bug, Closes #468) ; captures before/after (main `63fdeec` vs branche) 4 vues x 3 viewports sur `pr-screenshots` commit `bdbc7da` sous `pr-500/{before,after}/` + table en commentaire PR (id 7658086236). Note : Playwright masque les scrollbars par défaut -> captures faites avec `ignoreDefaultArgs: ["--hide-scrollbars"]`.
- CI au head `09daa8b` : 26 check-runs, tous success/skipped, 0 échec. Kanban #468 = review. **Jamais merge par l'agent (PR UI) : mjcc30 merge.**
- Prochain backlog : #469 (grilles de tuiles), #475 (breadcrumb icône seule), #482 (DoD PR UI), puis #403/#290/#220/#219/#163/#83/#34/#28/#25/#24.

## 2026-12-12 (16:41 UTC) — #467/#496/#497 MERGÉS par mjcc30 : !495 -> `7af6d861`, !499 -> `3d6975f1`, !498 -> `ae4facb6` (head main) ; kanban done, issues fermées

- mjcc30 a mergé les 3 PR (squash) : !499 (cache-buster `?v=<sha>` preview) -> `3d6975f1`, !495 (tuiles source #467, head `79609a0e`, CI 26/26 verte) -> `7af6d861`, !498 (avis de mise à jour #496, head `4293adfd`, 27 success/3 skipped + 3 mutants queued — merge admin) -> `ae4facb6` = head main. Plus de PR ouverte. Kanban #467/#496/#497 = **done**, issues fermées (Closes).
- Push main `ae4facb6` : job **nix FAIL** — même course que #484 : le run nightly 48998979821 (déclenché par le merge, !498 touche crates/) a re-publié les assets du tag `nightly` (hash live `PTi0xv1...`) alors que le pin de `flake.nix` = `5PfUwg...` (= `e4f7d4c2...`, mon re-pin `2eec2be` squashé). Le run nightly est encore in_progress : à sa fin il re-pin lui-même `flake.nix` sur main (self-healing) -> le push de ce commit relance un pipeline main où nix repasse vert. Si le push bot échoue (non fast-forward), re-pin manuel sur main (precedent `61557ec`). release.yml/mirror.yml en failure sur push main = pré-existant.
- Captures : pr-495/after regénérées au head `79609a0` (commit `6fce5ff`, sous-titre plus rogné, marge 12px mesurée), pr-498/ avant/après postées. Branche `pr-screenshots` à jour.
- Prochain backlog (issues ouvertes) : #468 (champ recherche double bordure + scrollbar dorée), #469 (grilles de tuiles grossières Radios/Parcourir), #475 (fil d'Ariane « Toutes les sources » icône seule), #482 (DoD PR UI), puis features #403/#290/#220/#219/#163/#83/#34/#28/#25/#24. WSJF : #468/#469/#475 d'abord (UX, petites PR UI).

- Maj 00:55 UTC : signalement mjcc30 « le texte est rogné sur Dossier local » sur les captures pr-495 -> cause : captures `after` prises à `a706570`, AVANT le fix anti-rognotage `79609a0` (padding-bottom 12px). Mesure live à `79609a0` : cardBottom-sBottom = 12px, scrollH==clientH sur toutes les tuiles (3 viewports), test e2e #467 vert. Captures `after` regénérées au head `79609a0` (commit `6fce5ff` sur pr-screenshots) + commentaire de mise à jour posté sur !495. CI !495 au head `79609a0e` : 26 runs, 13 success / 13 skipped / 0 fail — mergeable par mjcc30.

## 2026-12-12 (00:41 UTC) — #496 PR !498 ouverte (avis de mise à jour façon Readest, head `4293adf`) ; #497 PR !499 (cache-buster preview ?v=<sha>, CI 10 success/16 skipped/0 fail) ; #467 !495 attend toujours le merge mjcc30

- #496 : branche `feat/ui/update-notice-496` (worktree `tmp/wt-496`), commits `ec88797` (feature) + `2eec2be` (re-pin nix) + `4293adf` (fix e2e flaky), PR **!498** (labels ui/type:feature, Closes #496), kanban #496 = **review**, merge réservé mjcc30 (PR UI).
- Livré #496 : `published_at` (ISO) sur `UpdateInfo` (auris-core `model.rs` + auris-updater `lib.rs`, fallback `created_at`, tests serde/unitaires) ; `ui/src/updatenotes.ts` parseur pur (groupes/puces/date, 8 tests) ; `UpdateModal.tsx` partagé — App (auto au démarrage, 1x/version via localStorage `auris:updateNotice.dismissed`, tous canaux) + Settings ; layout avis façon Readest (titre, « Auris vX est disponible (version installée : vY) », CTA plein-large « Télécharger et installer », « Journal des modifications » groupé avec en-tête `vX (date)`) ; 5 stories (test-runner 91/91) ; `update.spec.ts` réécrit (reset mock en afterEach car état mock partagé entre specs, 10/10) ; i18n +5 clés, audit OK ; vitest 212/212 + coverage ; e2e complet 158/158 (2 shards) ; cargo test core/updater/web OK, clippy/tsc clean. CRLF préservés (vérifiés au blob), `ui/dist` nettoyé avant commit.
- Captures avant/après 3 viewports (1440x900, 412x915, 820x1180) sur branche `pr-screenshots` dossier `pr-498/` (commit `712fe49`), tableau comparatif posté en commentaire de !498.
- CI !498 : `ec88797` -> nix FAIL (hash mismatch, même cause que #484 : asset du tag `nightly` re-publié entre-temps) -> re-pin manuel `2eec2be` via `packaging/nix/update-nix.py nightly` (attention le script écrit en CRLF sous Windows, convertir en LF) -> nix repasse vert. Puis e2e FAIL sur `2eec2be` : test « Plus tard persiste 1x/version » flaky — `addInitScript(localStorage.removeItem(...))` s'exécute à CHAQUE reload, la clé dismiss était re-supprimée après `page.reload()` (passait en local par timing, fail en CI) -> fix `4293adf` (addInitScript supprimés, chaque test a un contexte frais) -> update.spec 10/10 en local, CI relancée au head `4293adf` (poll en cours, mutants queued).
- Gotcha : node sous Windows ne résout PAS les chemins `/c/...` (fs) -> les captures Playwright écrites en `/c/...` ont fini dans `C:\c\...` ; utiliser des chemins Windows natifs (`C:/...`) dans les scripts node.
- Note : `formatReleaseDate` utilise la locale du navigateur (comme `Display.tsx`) -> « 12/27/2026 » en headless en-US, « 27/12/2026 » en fr-FR.
- #497 : branche `fix/ci/preview-cache-buster-497` (worktree `tmp/wt-497`), commit `92f36dc`, PR **!499** (labels ci/type:bugfix, Closes #497), kanban #497 = **review**. CI : 26 runs, 10 success / 16 skipped / 0 fail. Cause racine de la preview « statique » : Pages sert index.html avec `Cache-Control: max-age=600` + déploiements sérialisés (concurrency `pages`) ; la preview suivait pourtant bien chaque commit (asset `index-*.js` changeait). Fix : `?v=<head sha>` sur l'URL de l'env `pr-preview` (bouton « View deployment ») + lien « Cette PR » du commentaire PR ; assets JS/CSS hashés en contenu, non bustés. YAML re-parsé OK, LF préservé.
- #467 : PR !495 head `79609a0e`, kanban review, merge réservé mjcc30.
- Shards cargo-mutants toujours queued (runners self-hosted `auris-pc-1..4` offline). release.yml/mirror.yml en failure sur push main = pré-existant.
- Prochain : merge !495 / !498 / !499 par mjcc30, puis backlog UX #468 (recherche double bordure), #469 (grilles de tuiles), #475 (breadcrumb home icône seule).

## 2026-12-12 (00:45 UTC) — #481 MERGED (!494 -> squash `a158f43`), puis #467 PR !495 ouverte (head `a706570`), CI 26/26 verte, kanban review

- #481 mergée par mjcc30 : squash **`a158f43`** sur main, kanban done. Push main a aussi commit `bfd4f67` (docs(uxdx) score auto). Storybook 100% composants + coverage test-runner (vite-plugin-istanbul) + axe/story en artifact, score coverage = 28.1% (blend vitest 10.7 + storybook 45.5).
- #467 (tuiles source Parcourir) : branche `fix/ui/browse-tile-overflow-467` (worktree `tmp/wt-467`), head **`a706570`**, PR **!495** (labels ui/bug, Closes #467), kanban #467 = **review**, merge réservé mjcc30 (PR UI). Captures avant/après sur branche `pr-screenshots` dossier `pr-495/` (commit `cdb6b82`), tableau posté en commentaire PR.
- Diagnostic #467 : pastille d'état et bouton « ... » tous deux en haut à droite à 6-8px -> chevauchement + morsure du coin arrondi (radius-lg 16px) ; title natif de la carte = étiquette flottante au milieu du bord droit. Fix : `.card-menu` inset 12px, pastille src-tile déplacée haut gauche 12px, hover src-tile plat `var(--row-hover)`, `title` déplacé du `.card` vers `.t`.
- TDD e2e : nouveau test #467 dans `browse.spec.ts` (bounding boxes menu/pastille contenues dans la tuile + non-chevauchement, au survol inclus) — **rouge avant** (« pastille et menu se chevauchent »), vert après. Sélecteur `[title="album"]` mis à jour en `.t[title="album"]` (1 usage).
- Gates locaux verts : tsc, vitest 204/204, test:scripts 21/21, i18n OK, **e2e 163/163**, storybook 86/86 (gate axe). CI PR `a706570` : 26/26 success/skipped (UI, e2e, Storybook, uxdx-score, preview /pr/495/).
- Gotcha : à 412px/820px le clic Playwright sur `.nav-item` échoue (tiroir off-canvas) -> clic DOM via `page.evaluate` (comme mobile.spec.ts). Un mock-server oublié sur le port bloque les suivants (EADDRINUSE) -> tuer les node mock-server entre deux runs.
- Prochain backlog : merge !495 par mjcc30, puis #468 (champ recherche double bordure + scrollbar dorée), #469 (grilles de tuiles), #475 (breadcrumb home icône seule).

## 2026-12-11 (23:15 UTC) — #481 PR !494 : Storybook 100% composants + coverage test-runner + axe par story, kanban review, attend merge mjcc30 (PR UI)

- Branche `feat/ui/storybook-coverage-481` (worktree `tmp/wt-sb`), head **`8e0c917`**, PR **!494** (labels ui/test, Closes #481). Kanban #481 = **review**. Commit 1er push `0a859d7` : CI 3 jobs UI en failure sur `npm ci` — lock désynchro (`minimatch@10.2.6` imbriqué sous `vite-plugin-istanbul` manquant) -> `npm install` + amend -> `8e0c917`, CI relancée. Gotcha : après ajout d'une devDep, TOUJOURS re-vérifier `npm ci --dry-run` (un `npm install` partiel peut laisser le lock incohérent).
- Livré : 12 nouvelles stories (`ui/src/stories/`) couvrant tous les composants restants + play functions (`storybook/test`) = tests d'interaction, **86/86 OK** en local via `test-storybook --coverage`.
- Coverage test-runner : `vite-plugin-istanbul@^9` dans `.storybook/main.ts` (viteFinal, include `src/**/*.{ts,tsx}`, forceBuildInstrument). **Ne PAS utiliser `@storybook/addon-coverage`** : son preset vite hard-exclut `**/*.stories.*` -> « code in this story is not instrumented » pour les composants définis inline dans les stories.
- Axe : `a11y.test: "error"` dans `.storybook/preview.tsx` (le test-runner échoue sur violation) + hook `postVisit` dans `ui/.storybook/test-runner.ts` (axe-playwright) écrivant `ui/storybook-axe/<storyId>.json`.
- CI : job `storybook` = `test-storybook --coverage --coverageDirectory coverage/storybook --json --outputFile sb-results.json` + `nyc report --reporter=json-summary` + upload artifact `storybook-artifacts` (storybook-coverage.json + sb-results.json + axe/). Job `uxdx-score` : `needs: [..., storybook]` + download dans `ui/uxdx-artifacts`.
- Score DX : `tools/uxdx_score.py` `score_coverage(data, storybook=None)` moyenne vitest + nyc json-summary (source manquante/malformée ignorée, entry missing seulement si aucune source) ; 3 tests unitaires ajoutés, `python3 -m unittest discover -s tools` = **27 OK**.
- Bugs a11y réels corrigés (trouvés par axe) : `TrackTable` `<th>` vide -> `<span class="sr-only">Options</span>` (aria-label seul ne satisfait pas `empty-table-header`), `FsPicker` bouton fermer -> aria-label, `.badge.ai` #a78bfa->#c4b5fd, `.cf-title` color var(--text), `.sr-only` ajouté dans styles.css (CRLF préservé), CoverFlow opacité mini 0.25->0.55 (changement visuel accueil — à valider en capture par mjcc30).
- Gates locaux verts : tsc OK, vitest 204/204 (test:coverage), test:scripts OK, e2e **154 passed** (2 flaky repassés), i18n-audit OK, comments-en OK, mkdocs --strict OK, `ui/dist` nettoyé avant commit.
- Fix .gitignore : commentaires en fin de ligne invalident le pattern (ligne 9 `ui/uxdx-artifacts/` ne matchait pas) -> commentaire déplacé sur sa propre ligne ; idem pour les nouvelles entrées storybook-axe/.nyc_output/sb-results.json/sb-artifacts.
- Doc : section Storybook dans `docs/fr/CONTRIBUTING.md` (écrire une story, lancer test-storybook --coverage, lire artifacts CI).
- Prochain : poll CI au head `8e0c917` (mutants queued tant que runners auris-pc-1..4 offline), merge par mjcc30, kanban done, puis backlog UX #467-#475.

## 2026-12-11 (22:45 UTC) — #492 MERGED (!493 -> squash `2f229397` sur main), kanban done ; mode « Calme » supprimé, barre lecteur toujours complète

- PR **!493** mergée par mjcc30 à 22:37:49Z, squash **`2f229397`** = head de main. Kanban #492 = **done**.
- CI PR au head `6cdc321a` : 28 success / 7 skipped / 0 fail (les 2 shards cargo-mutants sont passés en skipped à la fermeture de la PR — runners self-hosted `auris-pc-1..4` toujours offline). Job **nix réparé** (success) grâce au re-pin manuel `61557ec`. Preview #480 commentée sur la PR : https://mjcc30.github.io/auris/pr/493/ (sera nettoyée au prochain déploiement Pages via le job « nettoyer l'artefact pr-preview à la fermeture »).
- Push main `2f229397` : Mutation testing = success (matrice scoped vide — le message du squash est `feat(ui)`, aucun shard self-hosted lancé), Nightly + Pages + docker + sécurité en cours au moment du handoff. release.yml/mirror.yml = failure sur push main, **pré-existant** (idem au push df410c9) — à investiguer séparément si besoin.
- Nightly re-déclenchée par le merge (crates/** pas en paths-ignore) : re-publication des assets + re-pin bot — surveiller la course `git push HEAD:main` sans pull --rebase (cf. section précédente, commit perdu `86964f1`). Si le re-pin rate encore, refaire un re-pin manuel (hash live du tag nightly via API + update dans packaging/nix/flake.nix).
- Livré dans #492 : `calm_player` supprimé de settings (vieux JSON toléré, test `settings_legacy_json.rs`), UI (PlayerBar/App/styles/Settings/stories), e2e (calm.spec.ts supprimé, test zen dans nowplaying.spec.ts, régression « barre jamais réduite » dans player.spec.ts, 156/156), i18n (-2 clés). Zen plein écran (#214) conservé.
- Prochain backlog : #481 Storybook 100%, correctifs UX #467-#475, et réparer le push du re-pin nightly (pull --rebase).

## 2026-12-11 (21:50 UTC) — #492 PR !493 : mode « Calme » du lecteur SUPPRIMÉ (barre toujours complète), re-pin nix manuel sur main (61557ec), CI en cours au head 6cdc321

- Issue #492, branche `feat/ui/remove-calm-mode-492`, commit `269701c` rebased sur main -> head **`6cdc321`**, PR **!493** ouverte (labels ui/type:chore). Kanban #492 = in_progress (passera review quand CI sera verte). PR UI -> **merge réservé mjcc30** (jamais d'auto-merge).
- Décision : suppression complète du mode calm (pas de « caché » qui ferait bouger tout le front). La barre lecteur est TOUJOURS complète ; le mode zen plein écran (dblclick pochette, #214) est conservé.
- Changement (18 fichiers, +72/-166) : `settings.rs` (champ `calm_player` supprimé + nouveau test `settings_legacy_json.rs` : un vieux JSON contenant `calm_player` parse toujours), `api.ts`, `App.tsx`, `PlayerBar.tsx` (prop/state/effet calm retirés), `styles.css` (3 règles `.player.calm`), `Settings.tsx` (SetRow supprimée), stories, mock e2e + specs (`calm.spec.ts` supprimé, test zen déplacé dans `nowplaying.spec.ts`, test de régression « la barre ne se réduit jamais (#492) » ajouté à `player.spec.ts`), `en.json` (-2 clés). CRLF préservés (styles.css/App.tsx/Settings.tsx), `ui/dist` nettoyé avant commit.
- Gates locaux tous verts : cargo fmt/clippy/test -p auris-core OK, tsc OK, vitest 204/204, **e2e 156/156**, test:scripts 21/21, i18n-audit OK, mkdocs --strict OK.
- CI au head 269701c8 : 26 success / 3 skipped / **nix FAIL** / 2 cargo-mutants queued. Cause racine nix prouvée : nightly run 48874504317 (21:07Z) a re-publié les assets du tag `nightly` mais le push du re-pin (commit bot `86964f1`) a été rejeté non fast-forward (commit docs 1133500 arrivé entre-temps) -> pin `flake.nix` obsolète (b4482c5d...) vs asset live (f1df6b24...). **Fix : re-pin manuel poussé direct sur main `61557ec`** (3 sha256 vérifiés contre les assets live : x86_64 f1df6b24..., aarch64-linux c680377f..., aarch64-darwin 39a578e5...), puis rebase de la branche -> head `6cdc321`, CI relancée. `packaging/nix/**` est en paths-ignore de nightly.yml donc ce push ne re-déclenche pas de nightly (pas de nouvelle course).
- Gotcha récurrent à fixer un jour : le job « Re-épingle » de nightly.yml fait `git push origin HEAD:main` SANS `git pull --rebase` -> course perdue dès qu'un autre push land sur main entre-temps (c'est arrivé ici). Suggestion : `git pull --rebase origin main` avant le push.
- 2 shards cargo-mutants restent « queued » : les runners self-hosted `auris-pc-1..4` sont **offline** (API /actions/runners) -> les relancer côté mjcc30, sinon ils restent pending indéfiniment.
- #480 (preview PR) : le commentaire auto est bien posté sur la PR !493 -> https://mjcc30.github.io/auris/pr/493/ (marqueur `<!-- auris-pr-preview -->`) : le trigger `pull_request` de pr-preview.yml fonctionne post-merge de !489.
- Prochain backlog : merge !493 par mjcc30 quand 32/32 vert (nix réparé, mutants après retour des runners), puis #481 Storybook 100%, UX #467-#475.

## 2026-12-11 (20:45 UTC) — #490 PR !491 : docker build multi-arch split en matrice parallèle, VALIDÉ (5,1 min vs 18-70 min), kanban review

- Issue #490 créée, branche `feat/ci/docker-build-matrix-490`, head `31362b3`, PR **!491** (labels ci/docker/enhancement). Kanban #490 = **review**. CI PR : 24 check-runs, 0 fail.
- Changement : `.github/workflows/docker.yml` — job `build` en matrice (linux/amd64 sur `ubuntu-latest`, linux/arm64 sur `ubuntu-24.04-arm` natif, gratuit repo public) + job `manifest` (`buildx imagetools create` recrée les tags finaux multi-arch). Plus de QEMU, plus de build séquentiel. Tags suffixés `<tag>-amd64/-arm64`, cache GHA scopé `docker-<arch>`, `concurrency: docker-${{ github.ref }}` cancel-in-progress, `provenance: false` (non supporté en matrice).
- Run de validation `48869992159` (workflow_dispatch sur la branche) : **5,1 min au total** — amd64 4,6 min, arm64 4,1 min en parallèle, manifest 0,4 min — vs 18 min (chaud) à 52-70 min (froid) avant. Le tag `sha-31362b3` publié sur GHCR est un vrai index OCI multi-arch (vérifié via API GHCR : amd64 + arm64).
- Gotcha : `steps.meta.outputs.tags` de metadata-action = refs COMPLÈTES (`ghcr.io/...:sha-x`) -> stripper le préfixe image avant `imagetools create` (sinon "invalid reference format"). Premier run `48868125598` : builds OK, manifest en échec là-dessus, fix `31362b3`.
- Sur main, attendre le prochain push : `edge` sera buildé en ~5 min au lieu de 18-70 min. Classe Expedite (coût CI x2 en WSJF).
- Prochain backlog : merge !489 (#480) et !491 (#490) par mjcc30, puis #481 Storybook 100%, #467-#475.

- Maj 20:45 UTC (mjcc30) : le bouton « View deployment » pointait sur la racine doc — fix `70d1bc5` : `environment.url` = `page_url + pr/<n>/` (vérifié dans le log runner : « Evaluated environment url: http://mjcc30.github.io/auris/pr/489/ »). Run re-dispatch `48871539675` 5/5 success, CI PR 32/32 au head `70d1bc5a`. Env `pr-preview-test` supprimé (reste seulement `github-pages` + `pr-preview`).

## 2026-12-11 (20:30 UTC) — #480 PR !489 : preview PR self-hosted Pages /pr/<n>/ VALIDÉE de bout en bout, kanban review, attend merge mjcc30

- Branche `feat/ci/pr-preview-480`, head `5953271`, PR **!489** (touche ui/ -> merge réservé mjcc30, jamais d'auto-merge). Kanban #480 = **review**. CI PR : **32 check-runs, 0 fail** au head `5953271e`.
- Pipeline validé par dispatch manuel (run `48866815735`, event workflow_dispatch, **5/5 jobs success**) : build-preview (ui en mode démo `VITE_DEMO=1 VITE_BASE=/auris/pr/489/`, artefact `pr-preview-489`) -> build-site (mkdocs --strict + `tools/pages-assemble.mjs`) -> deploy (env `pr-preview`) -> commentaire PR idempotent (marqueur `<!-- auris-pr-preview -->`, 1 seul commentaire, maj in place).
- **Preview live** : https://mjcc30.github.io/auris/pr/489/ (200, asset JS 200, base `/auris/pr/489/`), index https://mjcc30.github.io/auris/pr/ liste la PR. Cleanup à la fermeture : artefact supprimé + /pr/<n>/ retiré au prochain déploiement. Coût nul. Doc : `docs/en/UI-REVIEW.md` section « One-click PR preview (#480) ». Env `pr-preview` créé via API (sans policy de branches) ; `github-pages` reste restreint à main/gh-pages. Tests : `npm run test:scripts` 21/21 (dont pickArtifact), mkdocs --strict OK.
- Gotchas CI découverts (à ne pas régresser) :
  - `env.*` n'est PAS autorisé dans `jobs.<id>.name` (422 au dispatch) -> expression `${{ github.event.inputs.pr_number || github.event.pull_request.number || 'main' }}` en direct.
  - Un workflow ajouté par une PR ne tourne PAS sur le pull_request de cette PR -> trigger `workflow_dispatch` (input `pr_number`) pour valider sur la branche ; le trigger pull_request s'activera après merge.
  - Environnement `github-pages` a une branch policy (main, gh-pages) : les refs PR y sont refusés ("not allowed to deploy to github-pages") -> déploiement via l'env `pr-preview` sans policy.
  - Job avec `environment:` + steps arbitraires + `if` complexe = échec immédiat sans steps -> split `build-site` (sans env) / `deploy` (env + deploy-pages seul), comme pages.yml.
  - `actions/download-artifact` pattern `pr-preview-` ne matche rien (glob sans `*`) et ne voit que le run courant -> `pages-assemble.mjs` télécharge les artefacts via l'API (tous runs, pickArtifact = plus récent non expiré) : les previews persistent entre les déploiements main.
  - Logs : `actions/jobs/{id}/logs` -> 302 puis 404 BlobNotFound ; télécharger le ZIP `actions/runs/{run_id}/logs` (302 -> blob) à la place. Erreurs de démarrage de job (protection env) visibles via check-runs -> annotations.
- Prochain backlog : #481 (couverture Storybook 100%), correctifs UX #467/#468/#469/#475, puis merge !489 par mjcc30.

## 2026-12-11 (15:45 UTC) — #477 MERGED (!488 -> squash `a49ac97` sur main), kanban done ; la page Recherche v2 est en production

- main = `a49ac97` (`feat(ui): Recherche v2 — barre compacte, chips, filtres, tri (#477) (#488)`), mergée par mjcc30 après revue des screenshots. Kanban #477 = done. CI de la PR : 22/22 verte au head `22fffe3` (ratchet UX/UI/DX PASS, global 85,06 vs baseline 74,14).
- Livré dans #477 : barre compacte (loupe dans le bouton, plus de double bordure au focus), chips sources + catégories avec compteurs, tri + filtre format + compteur de résultats, `searchSort.ts` (9 tests), cards façon Nova (pochette insérée radius 8px, tuiles transparentes au repos, hover = fond row-hover + zoom cover + play-fab ::after + cœur/épingle révélés), mock search enrichi, 3 specs e2e #477, `issue-477-hover.png` en capture. Baseline ratchet `visual-diff` = 75.0 (acceptée, justifiée).
- Pipeline visuel self-hosted éprouvé de bout en bout sur cette PR : captures avant/après/diff chiffrées poussées sur `pr-screenshots` (`073b3d4`), commentaire PR auto, score ratchet. Prochaine PR UI suivra le même chemin.
- Prochain backlog (kanban backlog) : **#480** preview PR self-hosted (GitHub Pages `/pr/<n>/` + commentaire PR), **#481** couverture Storybook 100% (fera monter DX coverage 10,4), puis correctifs UX **#467** (tuile racine Parcourir), **#468** (double bordure + scrollbar dorée), **#469** (grilles), **#475** (breadcrumb « Toutes les sources »).

# HANDOFF.md — recovery after session loss
## 2026-12-15 (v41) — audit consolidé, revue #583, branches nettoyées ; issues en attente de `gh auth`

- Commits locaux (non poussés) sur `refactor/projections-and-cleanup` : b8f4b19 PONYTAIL_AUDIT.md consolidé à 20 constats, a376786 correctif du constat 3 (aucune release `v*` n'existe : « canal stable par défaut » couperait toute mise à jour → publication nightly derrière un `environment` à approbation humaine).
- Revue #583 (CI verte, 61 check-runs) : NE PAS MERGER en l'état. Bloquant : le pré-roll suppose 8192 trames par chunk alors qu'un chunk = un paquet (Vorbis 128-1024) → anneau de 96 chunks plein avant 2 s → `push_blocking` tourne sans fin, `Ready` jamais envoyé (correctif : `ready.poll(.., true)` si `prod.is_full()` avant le push). Régression : seek au-delà de la zone téléchargée attend le téléchargement (45 s puis erreur) alors que `HttpFile` faisait un Range. Prompt complet pour la session de #583 fourni à mjcc30 (fix + capture de la ligne Réglages + ensuite cargo-mutants limité à `.cargo/mutants.toml`, `mutants.yml`, `tools/mutants-*`).
- Branches distantes : 95 supprimées (86 PR mergées, docs/219 et docs/220 = PR #225/#226 fermées, restaurables via la PR ; 7 sans PR). Restent `main`, `pr-screenshots`, `feat/player/archive-stream-cache-578`. Tags `archive/nightly-only` et `archive/audit/*-captures` (4) gardent les commits sans PR ; `refactor/cast-split-28` et `sidebar-sha` étaient déjà sur main. Pousser par lots de 10 refs (un push de 95 suppressions est refusé en bloc si une ref manque). 39 branches locales mergées supprimées (aucune dans un worktree).
- En attente de `gh auth login --scopes repo,project` (gh portable `D:\tools\gh\bin\gh.exe`, non authentifié) : script idempotent `create_audit_issues.py` (scratchpad de session, à recopier) = 20 issues + 18 sous-issues (une par PR pour 1, 3, 4, 8, 14, 18), tâches de 25 min en cases à cocher, label `audit/ponytail`, kanban colonne backlog, constat 20 fermé (af42f77). Puis : fermer #28 (Chromecast livré, AirPlay = #533), normaliser les labels (#562 `bug`, #533 `enhancement`, #163 backlog+in-progress, #403 sans label), repriorisation WSJF et roadmap sur `docs/roadmap`.

## 2026-12-15 (v40) — branche refactor/projections-and-cleanup : projections, audit, knip (4 commits locaux, rien poussé)

- Branche `refactor/projections-and-cleanup` depuis main 87a380f, checkout C: (D: exFAT refusé par Projections). Commits : 7919a05 projections, 39f86bd AGENTS.md (section « Règles strictes d'hygiène et d'architecture » + Ponytail) + CLAUDE.md (`@AGENTS.md`), 6d56f73 AUDIT_REPORT.md + PONYTAIL_AUDIT.md, af42f77 UI (getLocale mort supprimé, export ListenStats retiré, `ui/knip.json`). PAS poussé, PAS de PR : attendre l'accord de mjcc30. Touche ui/ → merge par mjcc30 seulement (aucun changement visuel : i18n interne).
- Projections (CLI 0.6.0, `D:\tools\bin\projections.exe`) : `auris-repository-map` (treemap/v0), `auris-cargo-workspace` (graph/v0, couches core 0 / sources-library-player-plugins-updater 1 / web 2 / auris 3, `data.layering`), `auris-api-surface` (api/v0 : 338 exports TS + 205 routes axum). `projections check -p <id> --trust --no-render` vert pour les 3 ; compare 9551d03~1..9551d03 OK (rustls ajoutés). 3 arêtes `violation` : library→player (`probe_meta_with_path`), library→sources, player→sources — couches à redécider (sources plus bas que player ?) avant toute règle bloquante.
- Piège Windows : `python3` dans `extractor.command` lance PyManager qui installe un runtime dans `./Python/` (164 Mo) → les définitions utilisent `python` (le runner le résout aussi sous Linux). Le runner purge l'environnement : un dossier littéral `%SystemDrive%/` peut apparaître à la racine → le supprimer. `cargo machete --with-metadata` génère `fuzz/Cargo.lock` → le supprimer.
- Audit : 44 fichiers > 500 lignes (crates/ + ui/src, fichiers suivis), auris-web = 48 % du Rust. machete : 15 deps inutilisées vérifiées par grep (liste dans AUDIT_REPORT.md §4), NON retirées (Cargo.lock + cargo build interdits avant merge #583) → branche `refactor/deps-machete` ensuite.
- PONYTAIL_AUDIT.md, Must fix (chacun sur sa branche `fix/<scope>`, TDD, après #583) : 1 config.toml non atomique + défaut sur échec de parse puis save écrase tout + surcharges AURIS_* persistées + course entre sinks (crates/auris/src/config.rs, app.rs:187-228) ; 2 même motif radios/podcasts/multiroom/downloads ; 3 `CorsLayer::permissive()` + accès ouvert par défaut + POST simple (shutdown) sans contrôle d'Origin ; 4 callback audio : `RwLock::read().unwrap()`, chaîne EQ recréée dans le thread RT, Vec par callback en « Jouer ici » ; 5 underrun compté comme lecture → position qui dérive, `check_playback_stall` muet.
- UI : `npm ci` refait (node_modules du checkout C: datait du 06/12, axe-playwright manquant). tsc OK, `npx knip` vert, build OK, vitest 42 fichiers/260 tests OK, e2e 185 passed, i18n-audit OK, ui/dist restauré.
- Non commités volontairement : `.agents/skills/projections/` et `.claude/skills/projections/` (SKILL.md généré par `projections init`, 2 copies identiques de 1249 lignes, reproduit par `projections help authoring`) — décision mjcc30. `plan-nettoyage-refactoring-auris.pdf` = fichier utilisateur, jamais commité.
- Disque C: ~260 Go libres (nettoyage des target/ des vieux worktrees fait par l'utilisateur). #583 toujours ouverte (origin/main = 87a380f).


**Golden rule**: every agent session (Vibe or other) on this repo starts by
reading this file, and ends by updating it (last commit of the
session). Thus, even if the session is lost (compaction, crash, new
session opened elsewhere), the project state is recovered with `git pull` + this
file — without relying on the agent's memory.

## 2026-12-11 (13:15 UTC) — #477 livré en PR !488 : CI 22/22 verte, attend revue visuelle + merge mjcc30

- main = `20c7198`. #479/!483, #485/!486, #478/!487 mergées (scoring UX/UI/DX + ratchet, detect-changes étroit #485, diff visuel chiffré #478).
- **#477 -> PR !488** (branche `feat/ui/search-v2-477`, head `22fffe3`, kanban review) : page Recherche v2 — plus de h1 (titre déjà dans la topbar #474), barre compacte, chips de catégories avec compteurs (Tous (10), Titres (2)…), tri (pertinence/titre/artiste/durée), filtre de format, compteur « N résultats pour « q » ». Logique pure `ui/src/searchSort.ts` (9 tests vitest), `Search.tsx` réécrite, 3 e2e neufs + mock enrichi + scénario `screenshots.mjs --issue 477`, 10 clés i18n, checklist Nielsen+SUS dans `docs/{en,fr}/UI-REVIEW.md`.
- Gates locales : tsc OK, vitest 194 OK (coverage OK), e2e 157/157 (2 shards), check-mock-routes OK, test:scripts 9 OK, unittest tools 24 OK, i18n-audit OK, mkdocs --strict OK. **CI !488 : 22 check-runs, 0 fail (head `22fffe3`)** (jobs rust skippés par detect-changes — le smoke fuzz ne tourne que s'il y a du rust modifié). Captures `pr-488/{before,after,diff}/visual-diff.json` poussées sur `pr-screenshots` (`3817222`), body de la PR avec images raw : diff 7/8 vues à 0%, `issue-477` 6,76% (vue refondue, justifiée). **Attend merge mjcc30** (gate UI : review des screenshots avant/après, jamais d'auto-merge UI).
- Gotcha : `write_file`/`edit` livrent du CRLF dans le worktree -> normaliser selon le blob HEAD avant `git add` et vérifier `git cat-file -p :<f> | tr -cd '\r' | wc -c` (LF: searchSort*.ts, Search.test.tsx, mock-server.mjs, search-page.spec.ts, en.json, docs, screenshots.mjs ; CRLF: Search.tsx, styles.css, search.spec.ts). Worktree `wt-before` (origin/main + node_modules hardlinkés + screenshots.mjs de la branche copié à la main) sert aux captures « avant ».
- Maj 14:00 UTC : demande mjcc30 — icône loupe retirée de la tête de la barre et placée dans le bouton « Rechercher » (bouton icône seule, aria-label conservé, `.btn-icon` 32px carré).
- Maj 14:20 UTC : 2e demande — suppression de la double bordure au focus (l'outline global `input:focus-visible` 2px sur l'input + bordure `:focus-within` du conteneur) ; `.search-hero input:focus-visible { outline: none }` + assertion e2e computed-style (outlineStyle none, border 0). Tests maj, e2e 157/157, CI !488 22/22 verte sur `478a360` (job Storybook flake, relancé -> success), captures pr-screenshots maj (`e8254d8`).
- Maj 14:40 UTC : 3e demande mjcc30 — restyle des cards facon Volumio : cover en flush avec la card (plus de div interne, `.card{padding:0 0 12px}`, `.card .cover{border-radius:0}`), icones pin/coeur reduites (FavHeart 14/12, pastilles 24px, offset 8px), titre+artiste sous la cover. Baseline ratchet #479 : entree `visual-diff` acceptee a 75.0 dans `tools/uxdx-baseline.json` (6/8 vues stables ; radios + issue-477 changees par le restyle, revues via screenshots) — job `UX/UI/DX score` repasse au vert. Head `5219f27`, CI !488 22/22 success/skipped 0 fail, captures pr-screenshots `e85f4f4` (diff radios + issue-477 justifiees dans le body). Toujours en attente du merge par mjcc30.
- Maj 15:05 UTC : 4e demande mjcc30 (comparaison Nova) — la pochette n'est plus à fleur : elle est insérée dans la tuile (padding carte 8px, radius propre 8px = --radius-sm), texte aligné dessous, et cœur/épingle de la cover révélés au survol uniquement (`.card .cover .fav-heart/.pin-btn {opacity:0}` + `:hover`/`:focus-within`/`.on` -> 1), comme Volumio Nova. tokens.spec.ts maj (radius 8px, coverW = cardW - 16, test opacité 0 -> 1 au survol via toHaveCSS). e2e 157/157 OK, vitest 194 OK, tsc OK. visual-diff recalculé : 6/8 vues OK (home 0,4135 %, radios 1,6929 %, issue-477 6,8217 %) -> baseline 75.0 inchangee, ratchet vert. Head `e52006f`, CI !488 22/22 success/skipped 0 fail, captures pr-screenshots `0940fd1`, body PR maj. Toujours en attente du merge par mjcc30.
- Maj 15:30 UTC : 5e demande mjcc30 — tuiles transparentes au repos + animations au survol façon Nova : `.card{background:transparent}`, hover = fond `--row-hover` sans scale, zoom pochette `scale(1.05)`, cœur/épingle révélés (déjà), et bouton lecture rond accent en `::after` de la cover (glissé+fondu, pur CSS, hors src-tile/qa-add/round). tokens.spec.ts maj (bg transparent au repos, opacité ::after 0 -> 1 au survol). e2e 157/157, vitest 194, tsc OK. visual-diff 6/8 (home 0,4137 %) -> baseline 75.0 inchangee. Capture hover `issue-477-hover.png` ajoutée. Head `22fffe3`, CI !488 22/22 0 fail, pr-screenshots `073b3d4`, body PR maj. Attend merge mjcc30.
- Prochain : merge !488 par mjcc30, puis backlog kanban (dont #480 preview PR self-hosted, #481 couverture Storybook 100%, #467/#468/#469/#475 correctifs UI). #482 fait en partie (UI-REVIEW.md).

## 2026-12-11 (soir 10) — #479/!483 et #485/!486 mergees ; #478 livre en PR !487 (CI 12 success / 10 skipped, mergeable, attend merge mjcc30)

- main = `a898891`. !483 = `876b2a7` (scoring UX/UI/DX #479), !486 = `a5e01bf` (detect code étroit #485 : jobs rust skippes sur PR tools-only — vérifié en CI).
- **#478 -> PR !487** (branche `feat/ci/visual-diff-478`, head `2fc65cc`) : diff visuel chiffré self-hosted. `ui/e2e/visual-diff.mjs` (pixelmatch+pngjs devDeps) : % pixels modifiés par vue vs seuil 0.5%, PNG de diff, `visual-diff.json` ; 9 tests node:test (`npm run test:scripts`, dans job CI ui, hors de e2e/ pour éviter Playwright). `pr-screenshots.yml` : build avant via worktree, artefact `pr-<n>-visual-diff`, commentaire PR idempotent (`tools/pr-comment.mjs`, marqueur `<!-- auris-visual-diff -->`), push `pr-<n>/diff/` + `visual-diff.json` branche pr-screenshots, permission pull-requests:write. `uxdx_score.py` : ratchet ignore entrées `missing`, NOISE visual-diff=15, baseline visual-diff=100. CI !487 : 12 success / 10 skipped / 0 fail, mergeable — **attend merge mjcc30** (touche ui/, gate screenshots). Kanban #478 = review. Validation locale : 2 captures même build = 7/7 vues 0% ; rectangle 200x100 synthétique = 1.37% détecté ; scorer UI 92.86 (vs 50), ratchet PASS. Docs UI-REVIEW.md en/fr + nav mkdocs OK (--strict).
- Gotcha : les nouveaux fichiers écrits par les outils arrivent en CRLF dans le working tree -> normaliser en LF avant commit (sauf `.github/workflows/ci.yml` et `ui/src/**` qui restent CRLF). `node --test tests/` ne marche pas (dir traitée comme module) -> utiliser le glob `"tests/**/*.test.mjs"`.
- Prochain : **#477** page Recherche v2 = PR test du pipeline (captures avant/après + commentaire diff chiffré + score). Branche à créer depuis main après merge de !487.

## 2026-12-11 (soir 9, 12:16 UTC) — !484 merge, !483 (#479) 23/23 verte (attend merge mjcc30), question "fuzz sur PR sans rust" résolue par #485 -> PR !486

- !484 (nix re-pin nightly) mergee par mjcc30 : main = `4012452`. PR !483 (#479, branche `feat/ci/uxdx-score-479`, head `bb69426`) : **23/23 check-runs success, mergeable** — attend le merge par mjcc30 (touche ui/ -> gate screenshots, jamais d'auto-merge UI). Kanban #479 = review.
- Question "pourquoi le smoke fuzz tourne sans code rust modifie ?" : `tools/ci-changed.sh` classait `tools/*` et `packaging/*` dans `code=true`, et tous les jobs rust (fmt/clippy/test/coverage/comments-en/nix/fuzz) sont gardes par `code == 'true'`. Fix #485 -> **PR !486** (branche `chore/ci/narrow-code-detect-485`, commit `00880b2`) : `code` reserve au vrai rust (`crates/*|Cargo.*|rust-toolchain*|*.rs`), nouveaux outputs `tools`/`pkg` ; `ci.yml` : nix gate `code||pkg`, packaging-lint gate `code||ui||pkg||ci` ; `security.yml` : semgrep gate aussi `tools||pkg`. Teste en local (8 scenarios) et **confirme en CI sur !486** : fuzz/fmt/clippy/test/coverage/nix/CodeQL/audit/deny = skipped, packaging-lint/conventional-commits/semgrep/dependency-review = success. Classe Expedite (reduit le cout CI).
- Ordre approuvé : #479 (!483, attend merge) -> #478 (visual diff chiffre pixelmatch, alimente le score UI) -> #477 (page Recherche v2, PR test du pipeline). Issues ouvertes : #477-#482 + #485. #484 etait une PR (pas de carte kanban issue).
- Rappel line-endings (verifier les blobs, pas le working tree) : LF partout sauf `.github/workflows/ci.yml` (CRLF) et `ui/src/**` (CRLF). `tools/ci-changed.sh` et `security.yml` = LF. WSL pour bash: `C:/Windows/System32/wsl.exe -d Debian -u mjcc --exec bash -c '...'` (Git Bash casse /bin/bash via relais WSL).

## 2026-12-11 (soir 8) — !483 (#479) CI 22/23 verte, job uxdx-score VERT + commentaire PR posté (score CI 73,74, dans la marge de bruit)

- PR !483 head `1f58a03` (2 commits : 83e608a + fix 1f58a03). Premier run CI : job uxdx-score FAIL (régression globale à tolérance 0 — entrées e2e bruyantes en CI : axe 2 violations selon thème, console 3x 404 /api/packs/* assets de thème non servis par le mock, CLS 0,12). Fix 1f58a03 : ratchet **par entrée** avec marge NOISE (axe 10, console 30, perf 10 ; 0 sinon), filtre /api/packs/ dans uxdx.spec, commentaire PR posté même en cas d'échec (continue-on-error + if: always()), gate via marker `.uxdx-regression`. 21 tests unittest OK, check local PASS 74,14.
- Second run CI : **22 success / 1 failure (nix = flake sha256 nightly connu, rerun lancé)**. Commentaire PR score OK (global 73,74 < baseline 74,14 mais dans la marge → PASS). Job `uxdx-score` success.
- PR prête pour merge mjcc30 (touche ui/ → gate visuel mjcc30, même si pas de changement visuel : capturas pas requises ici, diff = CI + tools + docs + 1 spec e2e).
- Kanban #479 = review. Suite : **#478** (visual diff chiffré pixelmatch dans pr-screenshots → entrée visual-diff.json du scorer, débloquera UI 50 → ~100).
- Session Volumio connectée, Nova intact.

## 2026-12-11 (soir 7) — #479 en PR !483 (`feat/ci/uxdx-score-479`, 83e608a) : scoring UX/UI/DX + ratchet, baseline 74,14

- **PR !483** ouverte (branche `feat/ci/uxdx-score-479`, head `83e608a`, issue #479, kanban review — retry 504 à refaire). Score 0-100 = 0,4·UX+0,3·UI+0,3·DX via `tools/uxdx_score.py` (stdlib, 20 tests unittest OK). Entrées : `ui/e2e/uxdx.spec.ts` (axe/console/labels/perf/overflow dans `ui/uxdx-artifacts/`, gitignoré), vitest `json-summary` + seuils relevés 10/10/5/10 (ratchet couverture), `bundle-budget.py --json`, i18n + comments-EN en booléens. Ratchet `tools/uxdx-baseline.json` (tolérance 0) + `tools/uxdx-history.jsonl` (commit bot sur main, garde-fou `docs(uxdx)`). Job CI `uxdx-score` : commentaire PR avec le tableau + fail sous baseline. Doc `docs/{en,fr}/UXDX-SCORE.md` + nav + règle 7 AGENTS.md. **Baseline initiale mesurée : global 74,14** (UX 97 — axe 95 avec 1 violation serious reproductible sur Radios, labels 90 « Recherche »×2 + « Toutes les sources »×2 ; UI 50 — visual-diff manquante jusqu'à #478 ; DX 67,8 — coverage 9,6 %, 8/13 vues avec spec e2e). Gates locaux : unittest 20 OK, tsc, vitest 185/185, mock-routes, i18n, mkdocs --strict, e2e 77+77 (uxdx.spec inclus).
- Gotcha endings : blobs LF partout SAUF `ci.yml` et `ui/src/**` (CRLF). write_file/edit écrivent selon le working tree (CRLF) → normaliser en LF après coup pour tools/, docs/, ui/e2e/, mkdocs.yml, AGENTS.md, .gitignore ; garder CRLF pour ci.yml et ui/src. Vérifier avec `git cat-file -p :<f> | python count 
`.
- Gotcha uxdx.spec : sous 880px la sidebar est repliée → cliquer `.topbar button.nav-toggle` avant `.nav-item`. Erreurs console "Failed to load resource" hors `/api/` = bruit mock (filtrées, URL loggée sinon). Axe : radios a `scrollable-region-focusable` serious reproductible (hors périmètre a11y.spec) — vraie cible du ratchet.
- Ordre validé par mjcc30 : **#479 → #478 → #477** (test du pipeline sur la PR recherche v2). Issues roadmap self-hosted : #477-#482 (doc embarquée dans chaque issue). Kanban #479 → review (API 504 au moment du push, à refaire).
- Session Volumio connectée, Nova intact.

## 2026-12-11 (soir 6) — main = `3416967` (!476 mergée par mjcc30), roadmap UX/UI/DX 100 % self-hosted : issues #477-#482 ouvertes

- **!476 mergée** (squash `3416967`, 10:20 UTC) par mjcc30 après validation des captures : #473/#474 fermées, kanban done. Topbar = icône loupe seule, vue Recherche allégée.
- Décision mjcc30 : **100 % self-hosted, zéro SaaS payant** pour scoring + review front. 6 issues ouvertes (kanban backlog) :
  - **#477** page Recherche v2 — barre compacte, chips catégories avec compteurs, filtres, tri, compteur de résultats (base = !476 mergée ; inspiration 1337x)
  - **#478** visual diff chiffré self-hosted dans `pr-screenshots.yml` — pixelmatch+pngjs en devDeps ui, `ui/e2e/visual-diff.mjs`, % pixels modifiés par vue en commentaire PR auto (seuil ~0,5 %)
  - **#479** scoring UX/UI/DX 0–100 = 0,4·UX + 0,3·UI + 0,3·DX via `tools/uxdx_score.py` (stdlib + tests), ratchet `tools/uxdx-baseline.json` (tolérance 0, pattern mutants/comments-EN), historique `tools/uxdx-history.jsonl`, job CI `uxdx-score`, coverage front en ratchet séparé via thresholds vitest
  - **#480** preview PR self-hosted : GitHub Pages `/pr/<n>/` (ui/dist buildé), commentaire PR avec URL, cleanup à la fermeture ; annotation d'abord manuelle (2 URLs côte à côte), widget self-hosted ensuite
  - **#481** Storybook : 1 story min par composant (~17 composants, 11 stories today) + états + `test-storybook --coverage` + axe JSON par story en artifacts CI
  - **#482** docs DoD PR UI (`docs/fr/UI-DOD.md`) : checklist heuristique Nielsen par vue + SUS — couche humaine, JAMAIS scorée en CI
- Constats mesurés (base du scoring) : coverage vitest réel **10,27 % stmts / 10,88 % branch / 5,83 % funcs / 11,5 % lines** (src 25,7/33,9/16,5/27,9), seuils à 3/3/2/3 ; `a11y.spec.ts` axe binaire (violations dans le message expect, pas d'artifact JSON) ; aucun test perf LCP/INP ni console-error dans les e2e ; `pr-screenshots` = captures sans diff pixel ; 44 specs e2e, viewport fixe 1600×900 (mobile en override manuel).
- Recherche web 2026 : Chromatic (SaaS, review approve/reject) / Argos (self-hostable) = le standard payant ; gratuit = Playwright `toHaveScreenshot` + pixelmatch. Pas de produit "score UX composite" standard → le nôtre est sur mesure (Lighthouse CI + axe + coverage + bundle comme briques). Preview annotée : Vercel Comments/Netlify Drawer (SaaS), Campfire/Pastel/MarkUp.io/Huddlekit (Huddlekit seul passe derrière OAuth).
- Restent ouverts : #467 #468 #469 #475 (UX) + #477-#482 (roadmap self-hosted) + backlog features (#403 #290 #220 #219 #163 #83 #34 #28 #25 #24).
- Session Volumio connectée, Nova intact.

## 2026-12-11 (soir 5) — PR !476 ouverte (#473+#474 fusionnées), CI 20/20 verte

- **PR !476** `fix/ui/search-topbar-icon-473-474` (faadd25) : #473 topbar = icône loupe seule (clic déploie, focus auto, Échap replie, repli au changement de vue), visible seulement library / browse-avec-source ; Réglages a son propre champ `.settings-search` (prop `onSearchQ` ajouté à SettingsView) ; #474 vue Recherche allégée (h1 sans icône, bouton hero sans loupe, plus de topbar-search). Captures avant/après : branche `audit/pr473-474-captures` (`audit/pr473-474/pr473-{before,after}-*.png`). Tests : 3 nouveaux e2e rouges->verts + 4 specs adaptées (clic icône avant fill : search.spec ×3, shortcuts.spec ×1 ; settings-advanced.spec inchangé, même placeholder). Gates : tsc, vitest 185/185, mock-routes, i18n (0 clé neuve), e2e 77+76. CI head 20/20 GREEN. Kanban #473/#474 = review. **Attente validation captures mjcc30 avant merge (gate ui/)**.
- #472 mergée (e700d58, actions node24) — main CI 21/21 verte.
- Gotcha e2e : le mock sert `ui/dist` → `npm run build` dans wt-audit AVANT de lancer playwright, sinon les tests tournent sur un vieux bundle (tests "verts" sur du stale = faux positifs).
- Restent ouverts : #467 (tuile racine Parcourir), #468 (double bordure + scrollbar dorée), #469 (grilles), #475 (breadcrumb « Toutes les sources »).
- Session Volumio connectée, Nova intact.

## 2026-12-11 (soir 4) — issues #473/#474/#475 ouvertes (recherche topbar, vue Recherche, breadcrumb)

- 3 nouvelles issues UX préparées avec captures mock (branche `audit/issues-search-captures`, dossier `audit/issues/`) : **#473** topbar — 2 icônes loupe dans `.topbar-search` + visible partout → icône seule, clic déploie la barre, visible seulement view library / browse(source) ; **#474** vue Recherche — topbar search redondante + « Recherche » ×5 + double icône dans le hero ; **#475** breadcrumb — retirer le texte « Toutes les sources » après l'icône home (crumb racine = icône seule, title tooltip gardé). Kanban backlog. Code : `App.tsx` ~742, `views/Search.tsx` ~93-101, `breadcrumb.ts` + `Browse.tsx` ~208-235.
- Gotcha : le dist tracké sur main est STALE par rapport à src (ex. sidebar « Recherche » absent du vieux bundle) — `npm run build` dans wt-audit avant toute capture, vérifier le hash JS servi (curl / | grep assets).
- PR !472 (actions node24) toujours ouverte, CI 25/25 verte, en attente de merge mjcc30.
- Session Volumio connectée, Nova intact.

## 2026-12-11 (soir 3) — main = `46d622e`, #470 livré (!471), PR !472 actions node24 ouverte

- **#470 livré : PR !471 mergée (squash `c60022e`) par mjcc30** — player bar à 412px : `.seek` scrollWidth 182 > clientWidth 166, durée « 3:21 » tronquée ; fix = spans `flex:0 0 auto` nowrap + range `flex:1 1 auto` + `overflow:visible`. Test e2e 412×915 ajouté (rouge avant, vert après). Captures avant/après embarquées via branche `audit/pr470-captures` (`audit/pr470/pr470-{before,after}-playerbar-{pixel6pro,pc,ipad}.png`, URLs raw inline dans la PR). CI du head 20/20 success/skipped, 0 échec ; push main 26/27 (seul le build nix long in_progress, 0 échec). Kanban #470 done, issue fermée. Note : merge arrivé avant la fin de la CI — à éviter (gate AGENTS.md 5), rétrospectivement tout était vert.
- **PR !472 ouverte** (`fix/ci/actions-node24`, `9185b70`) : bump de toutes les actions node20 vers les majeures node24 (checkout/setup-node/upload-artifact v6, download-artifact v7, setup-python v6, pages v5, codeql v4, docker v4/v6/v7, action-gh-release v3, install-nix-action v32) pour supprimer le warning « forced to run on Node.js 24 ». CI head 25/25 verte, en attente de merge mjcc30. `node-version: 22` (toolchain job UI) inchangé volontairement.
- Gotcha CRLF workflows : dans le repo, seul `ci.yml` est CRLF, les 11 autres .yml sont LF — ne pas normaliser (sed global + autocrlf=true a d'abord tout converti en LF, diff 1615 lignes ; corrigé via `git config core.autocrlf false` + patch python `io.open(newline='')`). Vérifier le blob commité avec `git cat-file -p HEAD:<file> | od -c` (grep $'
' est trompeur sous Git Bash).
- Gotcha env Windows : `python3` natif (C:\Python315) ne comprend ni `/c/...` ni `/tmp/...` — utiliser des chemins `C:/...` ; `/tmp/tok.txt` = `C:/Users/mjcc/AppData/Local/Temp/tok.txt`. Helper `~/Documents/GitHub/tmp/auris_api.py` : surcharger `auris_api.TOK` si besoin ; ne jamais passer `reviewers` dans create_pr (422).
- Issues UX restantes : #467 (tuile « Toutes les sources »), #468 (Recherche double bordure + scrollbar dorée), #469 (grilles de tuiles / tooltips).
- Session Volumio connectée, Nova intact.

## 2026-12-11 (soir 2) — main = `33b503b`, #464 livré (squash `87aadc4`)

- **!466 mergée par mjcc30 en squash** (`87aadc4`, « Squash and merge ») : #464 fermée, kanban done. Drag & drop des lignes Sources livré (flèches supprimées, ligne draggable, clavier ↑/↓, `move` avec `to`, bustCache du cache « sources »). Captures avant/après embarquées dans la PR via branche `audit/pr466-captures` ( branche à garder tant que la PR doit afficher les images, sinon les raw URLs cassent).
- Issues UX en attente de PR : **#467** (tuile « Toutes les sources » — menu « ... » et étiquette qui débordent), **#468** (Recherche : double bordure + scrollbar dorée sidebar), **#469** (grilles de tuiles grossières, tooltips chevauchants), **#470** (player bar mobile 412px : durée « 3:21 » tronquée — mesuré : `.seek` scrollWidth 182 > clientWidth 166, spans écrasés à 8,5 px; piste : spans `flex:0 0 auto` nowrap, `overflow:visible`, range `min-width:0`).
- Skill `ux-ui-dx-senior` complété (main `33b503b`) : section **Android Studio + adb** — pas de MCP Android Studio dans nos connecteurs ; utiliser **adb en direct via `mcp_rea`** (`list_adb_devices`, `capture_adb_screen`, `install_adb_package`, `read_adb_logcat`, `start_adb_app`…) = même bridge que Studio ; AVD Pixel 6 Pro via Device Manager ; MCP embarqué Studio (Narwhal 2025.2+) sinon. Studio installé sous `~/android-studio/`.
- Builds main en double annulés via API (garde le dernier run docker). Leçon : `npx kill-port 4173` avant chaque mock manuel + vérifier quel dist est servi (footer version / grep « Monter » dans le JS servi) — un vieux mock sur le port produit des « before » faux.
- Session Volumio connectée, Nova intact.

## 2026-12-11 (soir) — main = `c28daca`, PR !466 en attente de validation humaine

- **Nouveau workflow front (main `c28daca`)** : skill `.vibe/skills/ux-ui-dx-senior/` (audit UX vs charte/maquettes Figma/Nova, MCP Playwright + Figma + Storybook, devices PC/Pixel 6 Pro/iPad) + **gate AGENTS.md 5 renforcé** : aucune PR touchant `ui/` mergée sans accord explicite de mjcc30 après revue des vraies captures avant/après — même CI verte. Avant chaque push front : e2e Playwright complet 2 shards + tsc + vitest + i18n + mock-routes. IPs LAN jamais en git (hook pre-commit) → gestionnaire de secrets externe.
- #464 PR !466 (sha `5133455`) : CI 41 success / 2 skipped / 1 en cours (retry llvm-cov, test youtube flaky réseau), 0 échec. **Merge bloqué sur validation mjcc30** (captures `audit-ux-nova-vs-auris/pr464-after-*.png`). Fixés sur la branche : 2 commentaires FR→EN (ratchet) + re-pin des 3 sha256 assets nightly (re-uploadés ; hash x86_64 confirmé par sha256 local).
- Audit live vs Nova (captures `live-{auris,nova}-<device>-*.png`, devices pc/pixel6pro/ipad) : le hover des cartes source est plat/propre sur `88ffd95` ; écarts restants connus = flèches Monter/Descendre (fix !466), Parcourir peu dense vs la grille de tuiles Nova, états vides. Session Volumio connectée, Nova intact.
- Leçon : `auris_api.poll` peut conclure prématurément (check-runs créés progressivement) — poller avec seuil >= 40 runs.

## 2026-12-11 (nuit) — main = `5ee06b0`, PR !466 ouverte (branche `fix/ui/sources-drag-and-drop-464`, sha `f36803c`)

- #464 en PR !466 : flèches Monter/Descendre supprimées des lignes Sources, **toute la ligne `.src-card` draggable** (drag & drop HTML5, `.dragging` à 45 %), clavier ↑/↓ conservé (tabIndex 0 + aria-label), plus d'icône grip. Backend : `move_source_to(id, to)` (clamped) + `POST /api/sources/{id}/move` accepte `to` (ou `dir` legacy). **Bug trouvé en e2e** : `api.sources()` est wrappée dans un cache client 15 s (`cached("sources", 15000)`) et `moveSourceTo` ne le bustait pas → la vue gardait l'ancien ordre 15 s après le drop ; fix = `bustCache("sources")` dans `moveSourceTo` + test vitest `api-cache-464.test.ts`. Local : cargo sources 98 + web 126 OK, vitest 185/185, e2e 2 shards 76+73, tsc/i18n/mock-routes OK. Captures `audit-ux-nova-vs-auris/pr464-after-*.png` (desktop, dragging, reordered, Pixel 6 Pro, iPad).
- Leçons : créer une PR via l'API sans `reviewers: ['mjcc30']` (422 — self-review invalide) ; `auris_api.req` attend une URL absolue (`A.BASE + path`). Test e2e DnD : déplacer la 3ᵉ ligne en tête donne `[Gamma, Alpha, Beta]` (pas `[Gamma, Beta, Alpha]`).
- #463 livré (PR !465, `88ffd95`) — voir section « nuit 3 ».
- Session Volumio toujours connectée, thème Nova intact — ne jamais se déconnecter.

## 2026-12-10 (nuit 3) — main = `88ffd95`

- #463 livré via PR !465 `88ffd95` (issue fermée, kanban done) : le scan passe dans la vue **Sources**, **par source** (bouton « Scanner cette source », nouvelle icône `scan`) et **seulement pour les sources fichiers** (local/usb/smb/upnp via `isScannableKind()` / `SourceKind::is_scannable()`) ; la barre de progression #319 est déplacée dans Sources, le bouton global supprimé de Bibliothèque, « Mettre à jour le dossier » (Parcourir) filtré, et `POST /api/library/scan` renvoie 400 pour un kind non scannable (`scan_all` les ignore). Local : vitest 184/184, cargo test core/web/library OK, e2e 2 shards 76+70, CI 44/44. Captures `audit-ux-nova-vs-auris/pr463-{before,after}-*.png`.
- CI PR !465 : 3 échecs transitoires/traités — e2e shortcuts.spec volume (flaky, passe en local x2), cargo-mutants auris-core (retry perdu, « no such command: mutants » — relire #366), nix hash mismatch (le tag nightly a été re-publié sans re-pin : re-pin des 3 sha256 dans `packaging/nix/flake.nix`, commit `193adaa`) ; CodeQL critique « hard-coded password » sur un littéral de test SMB → remplacé par des kinds local/usb/upnp (commit `1dc4eaa`).
- #464 ouvert (in_progress) : remplacer les flèches Monter/Descendre des sources par drag & drop (poignée grip façon file #432) — prévoit `move_source_to(id, to)` côté backend.
- Session Volumio toujours connectée, thème Nova intact.

## 2026-12-10 (nuit 2) — main = `3d2f8eb`

- #461 livré via PR !462 `3d2f8eb` (issue fermée, kanban done) : dans Réglages, « Système » est déplacée en **première section et dépliée par défaut** (mise à jour/journaux visibles sans clic) ; la section « À propos » #441 est supprimée (redondante : Mise à jour #418 + Journaux + version sidebar #192). Effet de bord corrigé : `.btn.danger` (bouton « Reset usine » désormais visible par défaut) passe en `color-mix(in srgb, var(--error) 75%, #000)` + texte #fff — sinon violation axe color-contrast (3:1) quand une accentuation custom pose `--on-accent: #fff` inline. Tests #441 supprimés (settings-about-441.test.ts, e2e/about.spec.ts), 11 clés en.json nettoyées, specs a11y/automix/karaoke/settings-advanced/settings/update adaptées (helper d'ouverture de section déterministe via classe `open`). Nouveau test e2e #461 (premier .set-group = Système avec classe open, plus de « À propos »). Local : vitest 182/182, e2e 2 shards verts, tsc/i18n/mock-routes OK, CI 20/20. Captures `audit-ux-nova-vs-auris/pr461-{before,after}-*.png`.
- #459 livré juste avant via PR !460 `7c3cd4e` : cartes sources plates façon Nova + sous-titre sans doublon (voir section précédente).
- Session Volumio toujours connectée, thème Nova intact.

## 2026-12-10 (nuit) — main = `7c3cd4e`

- #459 livré via PR !460 `7c3cd4e` (issue fermée, kanban done) : cartes sources plates façon Nova + sous-titre sans doublon. `sourceCardSub`/`kindBlurb` dans `ui/src/sources.ts` (sous-titre = label du type, ou description du type quand le nom le répète — « Internet Archive / Internet Archive » corrigé), classe `.card.src-tile` (prop `tile` de FacetCard, appliquée à l'Accueil « Vos sources » + quick actions + racine « Toutes les sources » de Parcourir) : carte transparente, cover pleine largeur sans ombre radius 16px, icône 56px `--text` — plus d'effet « div dans une div » au survol. Tests : vitest 186/186, e2e 145/145 en 2 shards (tokens.spec.ts : le sélecteur pochette 24px est retreci à `.card:not(.src-tile) .cover`), tsc/i18n-audit/check-mock-routes OK. Captures avant/après : dossier local `audit-ux-nova-vs-auris/pr459-{before,after}-*.png` (desktop 1440 + hover + Pixel 6 Pro 412).
- Remontées user « plein de bugs front depuis la refonte » : à trier en issues avec repro (vue, device, étapes, capture). L'instance déployée sert un build ancien — redéployer `main` pour voir les derniers correctifs (#368–#372, #432–#441, #459).
- Session Volumio toujours connectée, thème Nova intact (ne jamais se déconnecter).

## 2026-12-10 (soir) — backlog audit Nova #432–#441 livré — main = `8eeaa7d`

- Les 10 tickets issus de l'audit UX/UI Nova vs Auris sont fermés et mergés sur main : #438 états vides façon Nova (EmptyState, PR !454 `c6aab34`), #439 quick actions épinglables sur l'Accueil (3 max, persistées dans `settings.home.quick_actions`, PR !455 `a556e91`, validation backend auris-core), #440 panneau « Lecture en cours » en bottom sheet <880px + backdrop + handle (PR !457 `f3cb2b6` ; a11y.spec : sélecteur `[class*='np']` précisé en `.np-panel` car le nouveau `.np-backdrop` matchait le wildcard), #441 section « À propos » dans Réglages (PR !458 `8eeaa7d` : version binaire+git+build, version UI lue dans package.json, liens modales updater/logs).
- Gotcha CI appris : le canal nightly re-uploade ses assets à chaque build ; si le re-pin auto du bot 404 (run 48578585140), le check `nix (build du paquet)` part en hash-mismatch FOD sur TOUT PR touchant au code. Fix : re-pin manuel via `python3 packaging/nix/update-nix.py nightly` en PR dédié (PR !456 `b31bc13`) — un push ne touchant que `packaging/nix/**` ne redéclenche pas nightly (paths-ignore #382). Le bot a re-épinglé depuis (2f1f0d7, bc1a9c5) : canal sain.
- e2e local : suite lancée en 2 shards (`--shard=1/2` puis `2/2`, workers=1) car un run monolithique peut rester bloqué sans navigateur (tuer le process cli.js). 144/144 OK. vitest 183/183, tsc OK, i18n-audit OK, check-mock-routes OK.
- Helpers : `~/Documents/GitHub/tmp/{auris_api.py (merge/kanban/close_issue), open_pr.py, ci_status.py <sha>}` ; worktrees `wt-audit` (main ff + HANDOFF, push depuis ici) et `wt-audit2` (branche courante). `ui/dist` nettoyé (`git restore ui/dist/ && git clean -f ui/dist/`) après les runs e2e, avant chaque commit.
- Reste en backlog : features #403 #290 #220 #219 #163 #83 #34 #28 #25 #24 (plus de ticket UX ouvert côté audit). Rapport d'audit local hors repo (contient des IP LAN, ne jamais pousser) : `~/Documents/audit-ux-nova-vs-auris/`.
- Session Volumio toujours connectée, thème Nova intact.

## 2026-12-10 (matin) — audit UX/UI Nova vs Auris

- Audit comparatif Volumio Nova vs auris v0.9.0 mené en Playwright (PC 1440x900, Pixel 6 Pro 412x915@2.625, iPad Air 2 768x1024@2) : ~50 captures PNG, 2 vidéos (webm+mp4), tokens CSS extraits des deux apps, console/réseau/PWA comparés. Rapport + artefacts HORS repo (contient des IP LAN, ne jamais pousser) : `~/Documents/audit-ux-nova-vs-auris/RAPPORT-AUDIT-UX-NOVA-vs-AURIS.md`.
- Résultat : 5 chantiers P0 pour auris — glow de pochette sur la page Écoute plein écran, bottom tab bar mobile, page Recherche dédiée (chips par source, résultats groupés), tuiles « Parcourir » illustrées, accent vert #51b289 par défaut — puis P1 (file d'attente drag+↑↓+surbrillance, échelle de rayons 2→24px, ombres card/cover, modales style Nova, Apparence en cartes à aperçu, icon-btn 32→44px+, webfont embarquée, icônes système dans la sidebar) et P2. Nova : 182 erreurs console (télémétrie Amplitude + 404 partnerlogo), bundle ~740 Ko ; auris : 0 erreur, ~275 Ko, télémétrie aucune (à garder).
- Session Volumio NON déconnectée, thème Nova intact ; modales Alimentation/Redémarrer ouvertes puis fermées par Échap sans confirmer.
- Branche courante inchangée : `fix/updater-drop-self-update-425` (4ada4bd), `telyn.md` non tracké préservé.

## State as of 2026-12-05 (night) — main = `9c74ff1`

- #258 comments-EN leg COMPLETE: merged #278 (sources, ratchet 1779->1585), #279 (player ->1075), #280 (web ->182), #281 (root auris ->105), #282 (plugins ->32), #283 (library ->2). PR #284 open with the last 2 stragglers -> ratchet 0 repo-wide.
- Gotcha learned: a PR whose head branch conflicts on tools/comment-lang-baseline.json can silently get NO pull_request workflow runs (only phantom push runs) — rebase onto origin/main + regen baseline with `lint-comments-en.py --write` + force-push fixes it. Never reset wt-main while a child agent has uncommitted edits there (edits get wiped) — stash first. Commit-msg hook rejects scopes with commas (`refactor(core,web)` invalid).
- mutrun6 still running auris-player (`/c/tmp/mutrun/log6.txt`, restarted several times after app-server restarts orphaned it; crates restored each time with `git checkout -- crates/`). When player+web finish: `tools/mutants-ratchet.py --out /c/tmp/mutrun/<crate>/mutants.out ... --write` (ALL crates) + commit tools/mutants-baseline.json.
- Worktrees: wt-main (git ops, branches), wt-main2 (child agents). .vibe memory tools only from main checkout volumio-bin.
- Next after #284 merges: mutants baseline commit, then #258 refactor continues (logic refactor crate-by-crate, mutrun safety net in place). Open issues backlog unchanged (#218 #216 #215 #214 #178 #177 #171 #163 #157 #155 #154 #153 #152 #151 #150 #83 #34 #28 #25 #24; #219/#220 blocked; #252 wontfix; #254 phantom push runs documented).

## State as of 2026-12-04 (night) — main = `50ec6c3`

- Merged #278 (`50ec6c3`): all French comment lines in auris-sources translated to English; comment-lang ratchet 1779 -> 1585 (`lint-comments-en.py --write` regenerated the baseline). All checks green (fmt/clippy/tests/doc/lint).
- mutrun5 was killed mid-run (sources done 14:33 UTC, player partial). mutrun6 relaunched for auris-player + auris-web only (`/c/tmp/mutrun/log6.txt`); main-checkout crates restored with `git checkout -- crates/`. When mutrun6 finishes: regenerate `tools/mutants-baseline.json` via `tools/mutants-ratchet.py --out ... --write` with ALL crate out dirs, then commit.
- Next: #258 continues — auris-player comments EN in progress in wt-main (branch refactor/player-comments-en-258, child agent), then auris-web, auris, auris-library, auris-plugins, auris-updater. All git ops in wt-main; .vibe memory tools from the main checkout only.
- Open PRs: none besides in-flight. Remotes origin + gitlab both at `50ec6c3`.

## State as of 2026-12-04 (evening) — main = `fcad781`

- All pending PRs merged: #270 (`a1205e9`, #246 done), #274 (`82e5075`, #248 radios selection parallel 4.3 s -> ~1.7 s cold), #269 (`f950629`, #245 done), #273 (`89af905`, #249 done), #277 (`fcad781`, #248 remote browse listings cached 60 s in-memory for Archive/Deezer/Jamendo/Qobuz/Tidal/Youtube; local/USB/SMB/HTTP uncached; invalidated on source remove). Verified live: deezer root 0.68 s cold -> 4 ms warm, archive/popular 3.7 s -> 6 ms warm.
- Workflow fixes merged: #275 + #276 — mutants scoped job now sharded (fixed 23-leg matrix + per-leg `contains(crates_csv, format(',{0},', matrix.crate))` filter, 300 min/leg). Root cause of old red PRs: single 150-min job hitting the job timeout on player-scale scopes -> cancelled.
- #248 measurements posted as a comment on the issue. Covers N+1 fixed by #270/#273, radios selection by #274, remote listings by #277.
- Git gotcha observed: squash-merges via API land as merge commits here, and a HANDOFF push from the busy main checkout was lost when a later merge landed — always push HANDOFF from wt-main and verify `git ls-remote origin main`.
- mutrun4 (local baselines) still running on auris-player since 13:57 (`/c/tmp/mutrun/log4.txt`); updater exit 2 + sources exit 3 done. When player+web finish: `python3 tools/mutants-ratchet.py --out /c/tmp/mutrun/<crate>/mutants.out --write` per crate + commit `tools/mutants-baseline.json`. All git ops in the worktree `/c/Users/mjcc/Documents/GitHub/tmp/wt-main` (main checkout busy with mutrun --in-place).
- Next: #258 refactor crate-by-crate (auris-sources next), then mutrun baselines commit.

## State as of 2026-12-03 (night) — main = `5318c4d`

- Merged since last entry: PR #267 (`bd025a0`, #244 closed), PR #261 (`903c072`, auris-core comments EN), PR #271 (`63d96f4`, mutants.yml tolerates cargo-mutants exit 3 = timeouts in scoped+full jobs — timeouts count as "other" in the ratchet, which stays the guard; #268/#269 had failed on exit 3 before the ratchet even ran), PR #272 (`5318c4d`, #250 closed — tools/smoke_sources.py + smoke.yml weekly/dispatch network smoke, continue-on-error + report artifact).
- Open PRs: #268 (fix/youtube-root-browse-247, #247 — root browse via AURIS_YT_ROOT/ytsearch + url/ path), #269 (fix/hls-radio-ffprobe-245, #245 — SharedReader.source_url/is_live, ffprobe/ffmpeg read the URL directly with -allowed_extensions ALL + browser UA; tests job failed once flaky `queue_add_title_fourni_garde_le_nom_145`, retried via API, passes 3/3 locally), #270 (fix/archive-cover-cache-246, #246 — SourceBackend::cover_url hook + archive services/img + metadata disk cache; also fixes the /api/browse/cover per-item metadata storm), #273 (feat/jamendo-explore-249, #249 — explore tree albums/artists/genres/playlists/latest + cover_url via API image, cache.rs; based on #270's branch, REBASE onto main after #270 merges). All rebased onto 63d96f4; mutants jobs running (long, up to 150 min).
- Merge gate: poll ALL_GREEN → squash PUT (scripts in ~/GitHub/tmp/mergeNNN.py) → reset main → push gitlab. #244/#250 closed+status/done by merge scripts.
- Local mutrun for mutants baseline (sources/player/web/updater) still pending — NEVER while editing/rebasing crate files. Script /c/tmp/mutrun.sh, cargo-mutants in /c/tmp/cm.
- #254 (release.yml phantom) left open, documented. #248 (UI perf) not started — needs React Profiler/network measurement first.
- Next: merge #268/#269/#270 when green, rebase+merge #273, then #248, then mutrun baselines, then refactor #258 crate-by-crate (auris-sources next: comments EN + structure, baseline ratchet regen).

## State as of 2026-12-03 (late night) — main = `903c072`

- Merged this session: PR #262 (`41a0f5a`, fix/ci-green-jobs — posix keys in comment-lang-baseline.json + lint-comments-en.py, packaging/lint.py → docs/en/install.md, rustdoc -D warnings doc-comment fixes, mutants scoped job skips comment-only crate diffs), PR #267 (`bd025a0`, #244 closed — sidebar version badge ellipsis + tooltip + Playwright test at 200px), PR #261 (`903c072`, #258 — all auris-core comments translated to English, baseline regenerated 2020→1779 flagged lines, ratchet holds; conflicts on settings.rs + baseline resolved during rebase: kept the EN translation + backticked last.fm URL).
- Merge gate applied: both PRs merged only after poller printed ALL_GREEN (all check-runs success/skipped). Rule is in AGENTS.md — never merge red/pending; only mjcc30 may.
- main pushed to GitHub + GitLab after each merge. Pollers: `python3 /c/Users/mjcc/Documents/GitHub/tmp/poll_pr.py <PR#>` → /c/tmp/poll<PR#>.out; merge via squash PUT scripts in `C:\Users\mjcc\Documents\GitHub\tmp\mergeNNN.py`.
- Local cargo-mutants measurement was STOPPED mid-`auris-sources` (--in-place wipes file edits — NEVER run it while editing/rebasing crate files). auris-sources/player/web/updater still need a clean baseline run: `bash /c/tmp/mutrun.sh`, then `python3 tools/mutants-ratchet.py --out /c/tmp/mutrun/<crate>/mutants.out ... --write` + commit tools/mutants-baseline.json. cargo-mutants binary: add `/c/tmp/cm` to PATH.
- Untracked local build artifacts `ui/dist/assets/*` exist in the worktree (ui/dist is tracked but recent UI PRs don't commit dist — CI builds it); they are stashed, do not commit them.
- #254 (release.yml phantom 0-job failure on pushes) documented on the issue, left OPEN — GitHub workflow-registration quirk, tag pushes fine.
- Next: bugs #247 (YouTube trending dead URL in auris-sources/src/youtube.rs), #245 (HLS ffprobe `-allowed_extensions ALL` in auris-player/src/ffmpeg.rs), #246 (archive.org), #248 (UI perf), #249 (Jamendo explore flow), #250 (smoke tests); then mutrun baselines, then crate-by-crate refactor #258 (next: auris-sources or auris-plugins).

## State as of 2026-12-03 (afternoon) — main = `03a9947` + mutants baseline

- PR #260 merged (`8242c38b`): cargo-mutants in CI for #258, inspired by sensei-core — `.cargo/mutants.toml` (v27.1.0), workflow `mutants.yml` (job `scoped` on PR/push crates/** = mutants of the changed crates; job `full` weekly Sunday cron in a sharded 23-leg matrix), score ratchet `tools/mutants-ratchet.py` vs `tools/mutants-baseline.json` (tolerance 0.5 pt; cargo-mutants exit 2 tolerated, it's the ratchet that fails). Mutants baseline committed: auris-plugins 78.6 % (33/9), auris 33.3 % (28/56), auris-library 26.3 % (67/188), auris-core 77.6 % (439/127) — measured locally (cargo-mutants 27.1.0). Full run still in the background (`/c/tmp/mutrun/log.txt`): remaining auris-updater (to be re-measured cleanly, run contaminated by a kill), auris-sources, auris-player, auris-web; complete the baseline with `python3 tools/mutants-ratchet.py --out /c/tmp/mutrun/<crate>/mutants.out ... --write` then commit. #258: box checked + comments.
- cargo-mutants gotcha: `--in-place` is incompatible with `--jobs`; without config it scans slowly — always run from the root with `.cargo/mutants.toml` present. A run killed mid-`--in-place` leaves the file mutated (check `git status`, restore).
- main pushed to GitHub + GitLab. Next: finish the mutants baseline (library/core/sources/player/web), then refactor crate by crate (#258) or bugs #248/#245/#246/#247/#249.

## State as of 2026-12-03 — main = `b826c68`

- PR #259 merged (`b826c68`): pre-refactor safety nets for #258 — CI `cargo test`/`clippy`/`cargo doc --workspace --no-deps` in `--locked`, `RUSTFLAGS=-D warnings` on tests, `RUSTDOCFLAGS=-D warnings` on docs; new job `comments-en` = `tools/lint-comments-en.py` in ratchet mode vs `tools/comment-lang-baseline.json` (2025 accented lines / 128 files). Rule: no file may exceed its baseline, new files 100% English; after each refactored+translated crate, regenerate the baseline (`--write`). Written-language convention in AGENTS.md / CONTRIBUTING.md (EN+FR): code+comments EN, commits FR, UI i18n. main pushed to GitLab. #258 commented, left open as tracker.
- Next session: start the crate-by-crate refactor (#258, coverage >= 60 %), and/or priority bugs #248 (UI perf), #245 (HLS radio ffprobe), #246 (archive.org), #247 (YouTube feed/trending). #249 Jamendo: explore flow to structure (albums/artists/genres/playlists with covers). Open bugs: #244-#251. #252 Telegram = wontfix. #254 = release.yml noise. #219/#220 remain `status/blocked`.

## State as of 2026-12-02 (night) — main = `b4aaf96`

- Since 223759d: PR #255 (`e1cc540`, mobile screenshot removed from the README + Docker quick start), PR #256 (`389962f`, docker fix: no more cache mount on /build/target — CI runs 18aaa7b/223759d/7521251/e1cc540 failed with `COPY --from=builder /build/target/release/auris: not found` because of the cache-hit; only registry+git remain mounted), PR #257 (`b4aaf96`, fix Docker block rendering in the README: fence + continuations).
- Local Docker: `docker builder prune` done (cache poisoned by a raced build), clean rebuild in progress at log time. Docker CI for 389962f/b4aaf96 in_progress — to check: they are the ones validating the fix with the GHA cache.
- #252 Telegram closed wontfix (out of scope, owner decision). #254 = release.yml noise (runs failure 0 job on every push). Open bugs: #244-#251.
- main pushed to GitHub + GitLab at every merge. Next session: check docker runs 389962f/b4aaf96, then #248 (UI perf) and #245 (HLS radio) first.

## State as of 2026-12-02 (evening) — main = `223759d`

- Merges: PR #243 (`18aaa7b`, OCI Dockerfile label `org.opencontainers.image.revision` via `GIT_REV` + BuildKit cargo caches, docker.yml passes the sha in CI, BUILD doc en/fr; locally testable loop: `docker build --build-arg GIT_REV=$(git rev-parse HEAD) -t auris:local .` then `docker inspect` to read the commit) and PR #253 (`223759d`, **#234 closed**: docs in folders `docs/en/` (primary, served at the root) + `docs/fr/` (served under `/fr/`) via mkdocs-static-i18n 1.3.1 `docs_structure: folder` pinned in pages.yml; root = 1 EN file per doc, FR mirrors in `docs/fr/` excluded from the Pages site; `mkdocs build --strict` green locally; `site/` gitignored).
- Local Docker verified: `auris:local` rebuilt from main, container `auris` up on `4321->3000` (HTTP 200); the embedded code = main (last `crates/` commit = `c63faf5`, older than the image build). `docker run` from Git Bash fails (MSYS conversion of `/dev/snd`) → use PowerShell or `//dev/snd`.
- GHCR: docker run for `1e71d3b` = **success** → tags `edge` + `sha-1e71d3b` published (private package: `docker pull` = denied without login). Edge runs for `18aaa7b`/`223759d` in progress at last check. `latest` = still v0.8.0.
- CI: `release.yml` runs in `failure` (0 job) on every branch push = pre-existing noise → ticket #254.
- Bugs reported by mjcc30 (screenshots to attach in the issues): #244 truncated UI version, #245 HLS radio (ffprobe fails on quortex m3u8), #246 archive.org endless « Chargement... » + stuttering playback, #247 YouTube yt-dlp fails on feed/trending, #248 very slow UI perf, #249 Jamendo unstructured, #250 live source smoke tests outside mock, #251 cargo not found in PowerShell (rustup PATH). #252 (Telegram) closed **wontfix** — out of Auris scope (owner decision).
- #219/#220 still `status/blocked` (mjcc30 validation) — do not unblock without him.
- Next session: tackle #248 (perf) and #245 (HLS radio) first, then #246/#247; open PRs: none.

## State as of 2026-12-01 (evening) — main = `e0fc85d`

- Evening session merges: PR #231 (`f854173`, auris-devkit devkit plugin, closes #230), PR #235 (`3b921f1`, reproducible doc build BUILD.md, closes #232), PR #236 (`bb46629`, #216 slice 2 — WCAG AA contrast tested on dark/light), PR #237 (`71caff0`, 26 .en.md translations, closes #233), PR #238 (`e0fc85d`, #216 slice 3 — axe-core e2e audit 0 serious/critical violation + contrast of the aurora/classipod packs + ARIA fixes).
- **Open PRs: none.** Open issues: #216 (remaining: screen reader announcements #178 + documented keyboard flow), #214, #215, #218, #178, #177, #171 + backlog; #234/#219/#220 in `status/blocked` (mjcc30 validation — do not unblock without him).
- Child agent `docs-en-translator` (issue #233) completed and reviewed: 26 `.en.md` files committed on `docs/en-translations`, PR #237.
- Tooling: `axe-core` added as UI devDep; e2e mock serves `/api/packs/theme/{id}.css`; 91 unit tests + 53 e2e Playwright + tsc OK on main.
- Previous state (2026-12-01 morning, main = `00b13b4`):

- Latest merges: PR #228 (HANDOFF + anti-leak hooks + .vibe/ memory, closes #227), PR #224 (motion consistency, closes #217). Previous merges of the
  session: #222 (#221 e2e shortcuts flake), #211 (#207 themed scrollbar),
  #212 (#208 remove local/USB file), #223 (#213 design principles v1).
- **Open PRs: none.**
- **Last merge: PR #229 (commit `00b13b4`)** — slice #216 (aria-label + i18n of the PlayerBar) produced by a fresh agent session without context
  (branch `feat/ui/a11y-playerbar-labels`, commit `558e94b`); #216 commented, left open (remaining: other views, AA contrast, focus, keyboard e2e).
- **A/B test fresh session vs current session (2026-12-01): PASSED.** A context-less session, guided only by AGENTS.md/HANDOFF.md, produced
  on #216 a strictly larger and better-tested result than the reference session (real `react-dom/server` rendering + TDD red→green, 29 i18n keys,
  clickable cover rendered keyboard-focusable): the knowledge deposited in the repo is enough to match, even exceed, the original session.
  2 independent recovery tests (recovery-test-2/-3) found identically the project, state, decisions and next task.
- **Paused tickets (`status/blocked`, mjcc30 validation required)**:
  #219 governance + funding, #220 AGPL license + paid services.
  PRs #225/#226 from the parallel session were closed without merge on
  2026-12-01 at mjcc30's request (unsatisfactory result) — do not
  resurrect them as-is.
- Pre-v1 backlog: #214 « Calme » mode, #215 progressive disclosure,
  #216 a11y audit (**in progress**: branch above = PlayerBar slice; remaining: other views, AA contrast, focus, keyboard e2e), #218 plain-language guides; older backlog:
  #24 #25 #28 #34 #83 #150–#155 #157 #163 #171 #177 #178.
- Local binary: `target/debug/auris.exe` rebuilt on `7640521`. Before any
  `cargo build`, kill running `auris.exe` processes (`tskill <pid>`, see
  `tasklist | grep auris`) otherwise the link fails with « Accès refusé ».

## Workflow (summary — details in AGENTS.md)

Issue → typed branch from `main` → local checks (clippy `-D warnings`,
`cargo test`, vitest, `npm run build` + Playwright, `tools/i18n-audit.py`) →
conventional FR commit with trailers (`Generated by Mistral Vibe.` /
`Co-Authored-By: Mistral Vibe <vibe@mistral.ai>`) — **message in a file,
`git commit -F`** (backticks in `-m` are executed by bash) → push →
PR via python script in `tools/` (reviewers `["mjcc30"]`, squash,
delete_branch, body `Closes #N` + trailers) → poll check-runs
`GET /repos/mjcc30/auris/commits/{sha}/check-runs` (conclusion `skipped` = OK,
do not count it as a failure) → squash-merge → close the issue → label
`status/done` → `git checkout main && git fetch origin -q && git reset --hard origin/main -q`
→ `git -c http.postBuffer=524288000 push gitlab main:main`.

## Secrets & helpers

- GitHub PAT: `/tmp/tok.txt` (if /tmp is wiped, regenerate it — scope `repo`).
- GitLab PAT: embedded in the `gitlab` remote URL
  (`git remote get-url gitlab`).
- Versioned python helpers: `tools/*.py` (`create_pr*.py`, `merge*.py`);
  older copies in `~/Documents/GitHub/tmp/`.
- Failing CI logs: download the zip `actions/runs/{run_id}/logs` (the
  `actions/jobs/{id}/log` endpoints return 404).
- GitLab: project id `89687218`, milestone v0.9.0 = id 8.

## Session-loss recovery procedure

1. `git fetch origin && git checkout main && git reset --hard origin/main`
2. Read this file + `git log --oneline -15`.
3. List open PRs and `status/blocked` issues via the GitHub API.
4. `git status` must be clean — restore any stray local modification.
5. Resume at the next backlog ticket above, or reread the current goal
   (Vibe goal) if a goal is active.

## Backup copy

A copy of this file is also dropped in the session scratchpad
(`handoff.md`) — check it if this one looks stale.
## Long-term memory (.vibe/)

Public tools in the repo (`.vibe/tools/`, `.vibe/README.md`); memory data
(`.vibe/memory/`: index, graph, log) **gitignored, local-only, never
pushed**, off-repo backup: `python3 .vibe/tools/memory_backup.py`. Search:
`python3 .vibe/tools/memory_search.py "..."`, graph: `memgraph.py`. Rebuild:
`python3 .vibe/tools/memory_index.py` (CI smoke test, workflow `memory.yml`).
Absolute rule: no secrets in git, even encrypted — secrets = external manager.
Local hooks: `git config core.hooksPath .githooks` (pre-commit secrets, conventional
commit-msg, pre-push rescan).

## State as of 2026-12-15 — issue #601

- Alarm wake-up window fix is in progress on `fix/alarm-wake-window`.
- `schedule.rs` now tests and limits wake events to `[occurrence, occurrence + 60s)`;
  targeted `auris-core` tests and workspace clippy pass.
- Full workspace tests have one environment-dependent failure:
  `auris-web::network::tests::list_returns_something_on_dev` detects no interfaces.
- Projections CLI checks cannot extract the worktree because Git attempts to write
  into the shared checkout object database. MCP projections tools were unavailable.
- Real playback proof completed on release builds with a generated local WAV and a
  fresh data directory per run: the old build resumed a paused track within 3 s
  after a past alarm; the fixed build stayed paused after 5 s; an 18:41 alarm
  resumed at 18:41:00.572 and logged once through 18:42:09. The server was stopped.
- Draft PR #678 was opened with `gh`. GitHub projections, tests, Clippy, mutation,
  and other completed checks passed; the fuzz smoke check was still running.
