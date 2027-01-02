# REST API v1 + WebSocket — Auris

Base: `http://<host>:3000`. All responses are JSON. Errors:
`{"error": "<message>"}` with a 4xx/5xx HTTP code. Browser requests from
another origin (`Origin` host other than `Host` / `X-Forwarded-Host`) get a
403; clients that send no `Origin` (curl, apps) are unaffected (#589).

## Player

| Method | Route | Body | Description |
|---|---|---|---|
| GET | `/api/state` | — | full player state (`PlayerState`); shorter with the `x-queue-rev` header, see [Light state](#light-state-queue_rev) |
| POST | `/api/player/play` | `{uri}` or `{track_id}` or `{queue:[Track], index}` | play; up to 32 MiB, see [Long track lists](#long-track-lists) |
| POST | `/api/player/pause` · `/resume` · `/stop` · `/next` · `/prev` | — | controls |
| POST | `/api/player/seek` | `{secs: number}` | position |
| POST | `/api/player/volume` | `{volume: 0-100}` | volume |
| POST | `/api/player/mute` | `{muted: bool}` | mute |
| POST | `/api/player/repeat` | `{mode: "off"|"all"|"one"}` | repeat |
| POST | `/api/player/shuffle` | `{enabled: bool}` | shuffle |

`PlayerState`:

```json
{
  "status": "playing|paused|stopped",
  "current": { "id": "...", "title": "...", "artist": "...", "album": "...",
               "duration_secs": 245.3, "uri": "src://...", "format": {"kind":"pcm","sample_rate":96000,"bits":24,"channels":2}, ... },
  "position_secs": 12.4, "duration_secs": 245.3,
  "volume": 80, "muted": false, "repeat": "off", "shuffle": false,
  "queue": [ /* Track[] */ ], "queue_index": 0,
  "audio_device": "DAC USB", "current_format": {"kind":"dsd","sample_rate":5644800,"channels":2},
  "resolved": {"uri": "src://yt/video/abc", "source_id": "yt", "source_name": "YouTube", "origin": "search"}
}
```

`resolved` (#833) is present only for a Spotify track or a track of a Deezer
source (#1217) whose copy is known: the copy actually played, read from the
match memory — `origin` is `"chosen"`
(the user picked it, #832) or `"search"` (found by the automatic matching,
remembered for the life of the process). Plain reads, no network; absent for
every other track. A track `format` may also be `{"kind":"codec","codec":"mp3"}`
when the source knows the codec but not the stream parameters without opening
(a Deezer 30 s excerpt, an archive.org file judged by its extension) — no rate,
depth or channel count is invented (#780).

### Light state (`queue_rev`)

The state repeats the whole queue, which is heavy when it is long. A client can
say which queue it already holds, and gets the tracks only when they changed
(#1023):

- WebSocket: connect to `/ws?queue_rev=N`;
- REST: send the header `x-queue-rev: N` with `GET /api/state`.

`N` is the last `queue_rev` received, or `0` for a client that holds no queue.
The answer is a `PlayerState` with one more field, `queue_rev`, the number of the
present queue. `queue` is left out when that number is `N`: keep the tracks you
have. When `queue` is there, replace your tracks and remember the new number.

- The number changes at each edit of the queue. Compare it for equality only. It
  is not reused after a restart of the server, so a client can send its last one
  when it reconnects.
- On `/ws`, the server remembers what it has sent on this connection. A light
  client never receives the `queue` message: a change of the queue comes as a
  `state` message that holds `queue`.
- An answer of `GET /api/state` without `queue` carries `Cache-Control: no-store`.
- Without the parameter or the header (or with a header that is not a number),
  nothing changes: the whole state, without `queue_rev`.

```bash
curl -s localhost:3000/api/state -H 'x-queue-rev: 0'
```

### Long track lists

`POST /api/player/play` and `POST /api/queue/append` accept a body of up to
32 MiB (#1016): the 16,622 tracks of a real library take 10.8 MiB. Above it, the
answer is `413` with `{"error": "track list too long: a request is limited to 32
MiB"}`. The other routes that read JSON keep a limit of 2 MB.

## Queue

| Method | Route | Description |
|---|---|---|
| GET | `/api/queue` | the queue |
| POST | `/api/queue` | adds a `Track` |
| POST | `/api/queue/add` | `{uri}` adds a file **or a whole folder** (`src://id/...`) |
| POST | `/api/queue/append` | `{uris: [...], titles?: [...]}` adds several files or folders at the end in one edit → `{added, state}`; `titles` follows the order of `uris`; up to 32 MiB, see [Long track lists](#long-track-lists) |
| POST | `/api/queue/move` | `{from, to}` reorders (400 if out of bounds); `queue_index` follows the current track |
| DELETE | `/api/queue/{index}` | removes |
| POST | `/api/queue/clear` | clears (and stops) |

A folder given to `/api/player/play`, `/api/queue/add` or `/api/queue/add-next`
becomes its tracks, never one entry of the queue. Local, USB, SMB, UPnP and
archive.org folders are walked with their sub-folders. A folder of an online
service (Qobuz, Tidal, Deezer, Jamendo, YouTube, Spotify), and an archive.org
page of items, gives its own tracks only, in the order of its list. A folder
without such a track, or a service that does not answer, is refused (`400`, a
sentence in `error`) and the queue stays as it is. An empty local or network
folder is refused by `play` and adds nothing with the two others.

`addToQueue` and `replaceAndPlay` of the Volumio API (`/api/v1/…` and
socket.io) give a `src://` address the same tracks. They refuse an unknown
source, a missing file and a file that is not audio (`400` on REST). Over
socket.io, what changes the queue runs in the order it was sent, and `stop` or
`pause` cancels a `play` still listing its folder.

## Library

| Method | Route | Description |
|---|---|---|
| GET | `/api/library/tracks` | all tracks |
| GET | `/api/library/albums` | albums (+ `cover_url`) |
| GET | `/api/library/albums/{id}` | `{album, tracks, cover_url}` |
| GET | `/api/library/artists` | artists |
| GET | `/api/library/artists/{id}` | `{artist, albums, tracks, cover_url}` — full artist page |
| GET | `/api/library/search?q=...` | full-text search (title/artist/album/genre) over tracks. `sources` (online services) keeps 30 results per service, counted apart for what plays and for folders; `total` counts them all |
| GET | `/api/library/cover/{track_id}` | image (JPEG/PNG) |
| GET | `/api/lyrics/{track_id}` | lyrics: `{source: "tag"|"lrclib"|"none", plain, synced: [[secs, line], ...]}` — embedded USLT/LYRICS (LRC) tag first, fallback [lrclib.net](https://lrclib.net); unknown track → 400. A track outside the library (Spotify link, direct URL — deliberately not recorded, #777) falls back to the engine's current or queued track with the same id (#833): `{source: "none"}` with empty lyrics, never probing the stream or querying lrclib |
| GET | `/api/lyrics/lookup?artist=...&title=...` | lyrics by artist and title, for the track a web radio announces (#672): same shape as `/api/lyrics/{track_id}` with `track_id: null`, read from lrclib.net only (`source`: `lrclib` / `none`); a blank `artist` or `title` answers `none` without any request. The player state (`/api/state`, WebSocket) gives the pair in `stream_track: {artist, title}`, parsed from the ICY `stream_title` and absent when the station sends no `Artist - Title` |
| GET | `/api/infos/{track_id}` | now-playing info: metadata, `album_info`, `comment` (COMM tag) and the artist's Wikipedia `bio` (`bio_source`: `cache` library / `wikipedia` / `none`); unknown track → 400. Same out-of-library fallback as `/api/lyrics` (#833): the track fields the server already knows, `bio` read from the sled cache only (no Wikipedia query, no library write), `album_info`/`musicbrainz` null |
| GET | `/api/library/albums/{id}/export` | exports the album as ZIP (tracks + covers) |
| POST | `/api/library/scan` | `{source_id?}` starts a scan (all sources if omitted) |
| GET | `/api/library/scan/status` | scan progress |

## Artist radio

| Method | Route | Description |
|---|---|---|
| GET | `/api/radios/artist?name=…` | web radios of the artist's genre: `{artist, tag, stations}` |
| POST | `/api/radios/artist-radio` | `{name}`: plays up to 8 of those radios → `{artist, tag, count, state}` |

The radio button of a track or of an artist uses the second route. The genre is chosen as follows (#1132):

1. the genres of the artist's tracks in the library (several genres in one tag are separated by `;`), the most frequent first. Tracks are matched on the artist name, ignoring case, or on the album artist when no track of that artist has a genre;
2. only when none of them gives at least 3 stations in the radio-browser.info directory: the tags of the artist on MusicBrainz, with the switch and address of the MusicBrainz settings and at most one request per second. A busy MusicBrainz (503) is asked once more after its `Retry-After`, 3 s at most; one that is out of reach is given up after 5 s. A genre found this way is kept in memory until the server restarts or the settings change.

In both steps the directory is asked for each genre as it is written, then for its parts (`Rap/Hip Hop` → `rap`, `hip hop`; separators `/`, `,`, `&`, `|` and line breaks), then for the parts without their first words (`Speed Metal` → `metal`), at most 8 calls per step. `R&B` is looked up as `rnb`, its name in the directory. `tag` in the answer is the one that gave the stations.

A failure answers 400 with `{error}`, one sentence in French for the page: no radio for this artist, MusicBrainz did not give the genre, or the radio directory does not answer (a call failed and no other genre gave a radio; the search stops at the second failed call). The detail is in the server log.

## Sources & browsing

| Method | Route | Description |
|---|---|---|
| GET | `/api/sources` | configured sources |
| POST | `/api/sources` | adds a source (`id`, `name`, `enabled` and `kind` required, else 422; an `id` already used → 400) |
| DELETE | `/api/sources/{id}` | deletes |
| PATCH | `/api/sources/{id}` | `{enabled}` enables/disables (persisted) |
| PUT | `/api/sources/{id}` | replaces the source (body = full source, identical `id` required, else 400; persisted) |
| POST | `/api/sources/{id}/test-playback` | playback probe (#538/#540, Qobuz & Tidal): resolves a track's signed stream URL server-side — body `{trackId?}` (default: first audio favorite); the URL is never returned, only `{ok, track_id, track, format}` |
| GET | `/api/browse?uri=...` | folder contents (`src://id/...`, `upnp://...`, m3u URL) |
| GET | `/api/browse/tree?uri=...` | **recursive** walk (audio files; a file = itself) |
| GET | `/api/browse/cover?uri=...` | folder cover: the folder's `cover.jpg`/`folder.jpg`/…, else the embedded cover of the 1st audio file (404 if none). A track of an online service (Qobuz, Tidal, Deezer, Jamendo, YouTube) gets the picture of its service, taken from the list that showed it |
| GET | `/api/usb/devices` | removable disks detected by the OS (`[{label, path}]`) |
| GET | `/api/upnp/discover` | UPnP servers on the LAN |
| POST | `/api/spotify/resolve` | `{url}` (`open.spotify.com/…` or `spotify:…` link: track, album, playlist, artist) → `{kind, name, tracks, cover_url?, artist?, year?}`, read without an account (#582): the embed page gives an anonymous token, then the whole album or playlist is read through the web player API (#852; the embed page, at most 100 tracks, is the fallback). `cover_url`, `artist` (album artists or playlist owner) and `year` feed the header of the album view. A track in the library keeps its URI; the others get `spotify:track:<id>`, matched on Qobuz, Tidal then YouTube when played. Play them with `POST /api/player/play {queue, index}`. An artist gives its top 10 |
| GET | `/api/spotify/candidates?uri=spotify:track:<id>` | copies of the track found on Qobuz, Tidal, archive.org and YouTube (#832): at most 5 `[{source_id, source_name, uri, title, duration_secs, duration_gap_secs, accepted, chosen}]`, the chosen copy first, then those the matching rules accept (`accepted`), then the others. `duration_gap_secs` = gap with the Spotify duration, `null` when one is unknown. Reads open.spotify.com and runs one search per source (one yt-dlp call for YouTube). 400 with an error naming the cause when nothing could be searched (no search source enabled, YouTube rate limit, yt-dlp missing) |
| PUT | `/api/spotify/match` | `{uri, chosen}` → `{uri, chosen}`: plays `chosen` (a `src://…` URI of a configured source, or an `http(s)://` URL) for the Spotify track `uri` from now on (#832). Kept on this machine only (library tree `match_overrides`); playback then neither reads open.spotify.com nor searches. 400 if `uri` is not a track, `chosen` is a `spotify:` URI or its source does not exist |
| DELETE | `/api/spotify/match?uri=spotify:track:<id>` | forgets the chosen copy → `{removed}` (`false` when there was none); the next play searches again (#832) |

### Duration-gap labels on Spotify match candidates (#871)

In the "Choisir une autre vidéo" (choose another video) menu of a Spotify track, each candidate copy is one line `source · title · duration · gap` (fields joined with ` · `, empty ones omitted). The gap label is formatted by `formatDurationGap` (`ui/src/spotifyMatch.ts`) from the candidate's `duration_gap_secs`:

| `duration_gap_secs` | Label |
|---|---|
| rounds to zero (`0`, `0.4`, `-0.4`) | `±0s` |
| positive (`17`, `16.6`) | `+17s` |
| negative (`-3`) | `-3s` |
| `null`, `undefined`, `NaN`, infinite | none — the label is omitted |

Conventions: the value is rounded with `Math.round` (nearest integer, halves toward +∞, so `16.6` → `+17s` and `-0.4` → `±0s`); the label is the sign (`+`, `-`, or `±` when the rounded value is zero) immediately followed by the rounded absolute value and `s`, with no space — `±0s`, `+17s`, `-3s`. Note: the server currently sends `duration_gap_secs` as the absolute value of the gap, so the labels seen in practice are `±0s` and `+Ns`; `-Ns` is the form the display format defines for negative values.

## Import / export & playlists

| Method | Route | Description |
|---|---|---|
| POST | `/api/transfer/copy` | `{from, to}` copies a file/folder between sources (`src://a/x` → `src://b/y`) → `{files, bytes, dirs, errors}`; read-only destination or `..` path → 400 |
| GET | `/api/export?uri=...&name=...` | exports a file/folder as **ZIP** (attachment) |
| GET | `/api/playlists` | playlist list |
| POST | `/api/playlists` | `{name, track_ids?}`; without `track_ids` = saves the current queue |
| GET | `/api/playlists/{id}` | `{playlist, tracks}` (resolved tracks) |
| PATCH | `/api/playlists/{id}` | `{name?, rules?, track_ids?}` → the playlist. `rules`: an object makes it a smart playlist with these rules; absent keeps them; `null` makes it a normal one (#1110), then empty if it was created smart, unless `track_ids` is sent too. `track_ids` is ignored for a smart playlist |
| DELETE | `/api/playlists/{id}` | deletes |
| POST | `/api/playlists/{id}/play` | plays the playlist |

Creating an SMB source:

```json
{ "id": "nas", "name": "NAS", "kind": "smb", "host": "192.168.1.10", "share": "music",
  "user": "...", "password": "...", "base_path": "", "enabled": true }
```

(`kind`: `local` `{path}` (folder, e.g. a mounted NTFS drive), `usb` `{path}` (removable stick/disk, writable), `smb` `{host,share,user,password,base_path}` (NAS, writable), `radio` `{url}` (stream), `http` `{base_url?}`, `upnp` `{url}`.
The `local`, `usb` and `smb` sources are **writable**: you can copy to them
from any other source. `src://` URIs accept percent-encoding
(`%20`) or raw spaces in the path.)

## Audio & system

| Method | Route | Description |
|---|---|---|
| GET | `/api/audio/devices` | DACs detected on **all** audio hosts (WASAPI/ALSA/CoreAudio…), deduplicated: a DAC hot-plugged appears without restarting (capabilities, rates, `is_default`, `is_bluetooth` #34) |
| POST | `/api/audio/device` | `{name?}` selects the DAC — name validated against the real list (400 + list of names if unknown), switches playback to `local` mode and **persists** `audio_device` + `output_mode` in `config.toml` (`null` = OS default output) |
| GET | `/api/system/info` | version, OS, uptime, counts |
| GET | `/api/system/update` | last update check (`?refresh=true` forces a fresh GitHub check, #402). In the Docker image (#952) `channel` is always `stable`; no published stable release is not an error (`update_available: false`), and the `notes` of a newer one start with how to update the container |
| POST | `/api/system/update` | applies the update: `{updated: true, info, restart_required: true}`, or `{updated: false, error}`. In the Docker image the in-place install is refused this way: pull the new image and recreate the container (#952). So is an install that can neither write the folder of its program nor use the root helper: `error`, and the `notes` of a newer release, say how to update by hand (#984) |
| POST | `/api/system/update/channel` | `{channel}` (`stable` or `nightly`): switches the channel and saves it to `config.toml` (#309): `{ok, channel}`, where `channel` is the one in use, always `stable` in the Docker image |
| GET | `/api/system/storage` | data-dir disk usage (`used/total/free_bytes`) |
| GET | `/api/system/logs` | last 400 log lines (raw text, ANSI stripped) |
| POST | `/api/system/reset` | factory reset: body `{"confirm":"RESET"}` (else 400) |
| POST | `/api/system/reboot` | reboots the machine (`power_control`, on by default #534; 403 if explicitly `false`) |
| POST | `/api/system/shutdown` | shuts the machine down (`power_control`, on by default #534; 403 if explicitly `false`) |
| POST | `/api/server/stop` | stops the server process cleanly, see [Server control](#server-control-command-line-only) (#896) |
| POST | `/api/server/reload` | reads `config.toml` again, see [Server control](#server-control-command-line-only) (#896) |
| GET | `/api/remote-access` | Tailscale remote access, **read-only** (#850, [guide](REMOTE-ACCESS.md)): `{state, url?, commands[], https_port, auris_port, security}`. `state` is `not_installed` · `stopped` · `not_published` · `ready` (`url` only when ready); `commands` = `[{id: "install"\|"up"\|"serve", command, done}]` with the exact lines for this machine; `https_port` is 443, else 8443, else 10000 when taken; `security` = `{token_configured, behind_tls_proxy}`. This route only runs `tailscale status --json` and `tailscale serve status --json`, never a write command. Behind the access token like the rest of the API |
| GET | `/api/remote-access/tailscale/status` | Status of the Tailscale binary Auris can use (#874): `{installed, version, path, source, managed_path}`; `source` is `data` (`<data_dir>/bin`, managed by Auris) or `path` (PATH). Read-only |
| POST | `/api/remote-access/tailscale/install` | Downloads the official stable static tarball for the host platform (pkgs.tailscale.com, SHA256 verified against the published `.sha256`) into `<data_dir>/bin/` (#874): `{installed, version, path, release}`, or `{installed: false, error}`. Linux only (no static tarball for Windows/macOS). The UI asks for consent first |
| POST | `/api/remote-access/tailscale/up` | Runs `tailscale up` on the first binary found (managed, then PATH, then the default install locations), bounded wait (#874): `{ok, output, login_url?, error?}`. On a headless server `login_url` is the `https://login.tailscale.com/a/...` address to open to authenticate; `output` keeps whatever the command printed before the timeout |
| POST | `/api/remote-access/tailscale/serve` | Runs `tailscale serve --bg --https=<port> http://127.0.0.1:<auris_port>` on the first free HTTPS port (#874): `{ok, output, error?}`. On success it also publishes port 80 as a [redirect to HTTPS](REMOTE-ACCESS.md#the-name-typed-without-https), unless that port is already used (#940) |
| DELETE | `/api/remote-access/tailscale/serve` | Switches remote access off (#940): removes the port 80 redirect and the HTTPS entries that lead to this Auris, no other: `{ok, output, error?}`; nothing to remove is `ok`. `ok` is false with `error` when the `tailscale serve` configuration cannot be read |

A request carrying the `Tailscale-Funnel-Request` header (it came through
Tailscale Funnel, i.e. from the public Internet) gets a bare `404` on every
route, before authentication. Over HTTPS (`system.behind_tls_proxy` set, or
`X-Forwarded-Proto: https`) the `auris_session` cookie is `Secure`.

### Server control (command line only)

Used by `auris stop`, `restart` and `reload` ([CLI reference](cli.md), #896).

- `POST /api/server/stop` stops the server process, not the machine (that is
  `/api/system/shutdown`). Reply, sent just before the stop:
  `{"pid": 1234, "args": ["serve", "--no-open", …]}`, where `args` starts the
  same server again.
- `POST /api/server/reload` reads `config.toml` again without interrupting
  playback. Reply: `{"applied": ["settings.playback.max_volume"],
  "restart_required": ["port"]}`, keys only, never their values. `400 {"error"}`
  when the file is missing or invalid: nothing changes.

Both answer only to the same machine: `403` for a peer that is not a loopback
address (including the machine's own network address), for a request with an
`Origin`, `Sec-Fetch-Site` or forwarding header, and for a `Host` that is not a
loopback address; `401` without the access token when one is set.

## Settings (menu "Settings" à la Volumio Nova)

| Method | Route | Description |
|---|---|---|
| GET | `/api/settings` | current settings (persisted in `config.toml`, `[settings]` section) |
| PUT | `/api/settings` | replaces the settings (validated, 400 if invalid), hot-applied to the engine |
| GET | `/api/stream-cache` | remote-stream cache state: `{enabled, bytes, files, quota_bytes}` |
| DELETE | `/api/stream-cache` | clears inactive cached streams and returns the updated state |
| GET | `/api/music-apps` | what an app on another device needs (#1087): `{lan_address, web_port, mpd: {port, listening, error}}`; `error` is `port_in_use`, `unavailable` or `null` |

Sections: `playback` (volume curve, `max_volume`, `volume_mode` software/disabled,
gapless, `stream_cache_enabled` (progressive Internet Archive audio cache, enabled
by default, 2 GiB LRU quota), resampling, `dsd_mode`, `sleep_timer` in minutes (one-shot, null = off),
`wake_time` "HH:MM" local time (null = off), `eq`: parametric equalizer
`{enabled, bands: [{freq_hz, gain_db}]}` 10 ISO bands 31 Hz – 16 kHz, ±20 dB),
`appearance` (dark/light/system theme, `accent` `#RRGGBB`, `background`),
`home` (`quick_actions`: up to 3 pinned home quick actions, encoded
`source:<id>` / `radio:<id>` / `folder:<src-uri>`),
`system` (`device_name`, `timezone`), `network` (`hostname`, and one switch for each
server other apps connect to: `subsonic_server`, `mpd_server`, `dlna_renderer`, all on
by default, #1087),
`sources` (`metadata_discovery`),
`bluetooth` (`enabled`, `auto_connect` of trusted devices at startup,
`preferred`: MAC `AA:BB:CC:DD:EE:FF` or name fragment, #34). `PlayerState` also exposes `max_volume` and
`volume_mode` so the UI hides the volume in bit-perfect mode.

| Method | Route | Description |
|---|---|---|
| GET | `/api/alarms` | alarm state: `{sleep_timer, sleep_remaining_secs, wake_time}` |

A background task (1 tick/s) applies the alarms: when the sleep timer expires,
playback pauses (one-shot); at wake time, playback resumes
(paused → resume, stopped → replay the queue). Both send an `alarm` WS event.
The equalizer is applied in the audio callback (RBJ biquads, before the volume gain),
on the local DAC as in "Play here", and hot-updates without a glitch.

### Backup and restore (#40, #1165)

| Method | Route | Description |
|---|---|---|
| GET | `/api/settings/backup` | ZIP of `config.toml`, the settings, the user data and the records of what it names |
| POST | `/api/settings/restore` | body = that ZIP, 64 MiB at most (413 above) |
| POST | `/api/settings/backup/webdav` | `{url, name?, user?, password?}`: sends the ZIP to a WebDAV folder |
| POST | `/api/settings/restore/webdav` | `{url, user?, password?}`: restores a ZIP fetched from WebDAV |

A restore is one change: everything is checked first, and an error leaves `config.toml` and the
library as they were. One that a crash cuts is finished by the next start before it answers any
request; if it cannot (full disk), the restore is undone and this start fails with the reason: the
next one is a normal one. It answers `{files, restored, config_restored, entries, message}`:

- `entries` counts, for each kind (`playlists`, `favorites`, `history`…), the entries `saved`,
  those `waiting` for a scan to find their file, and those `not_found`: nothing says what they
  are. Their track had left the library, or the backup was made before 0.9.2 on another install.
- `message` is a sentence for the user when some entries have no music here, else `null`.

A track is found by its id, then by its address, then by its tags: same title, artist, album, disc
and track number, and same length within 2 s. Among those, a file of the same size is the same
file, moved. Else the only file of the same format is taken; when there are two, none is. A file
is only looked for elsewhere when its own source is no longer declared, here or in the restored
`config.toml`, or was scanned to its end, has files and does not have this one: a NAS that is off
keeps its tracks. A file chosen for a Spotify track follows in the same way; while it is missing,
the track plays from a search.

## Bluetooth output (#34)

Device management goes through BlueZ `bluetoothctl` on Linux (binary
overridable via `AURIS_BLUETOOTHCTL_BIN`); on Windows, pairing is done in the
OS settings and connected Bluetooth devices appear as regular WASAPI outputs
(`is_bluetooth` in `/api/audio/devices`). The audio itself flows through the
system sound server: a connected A2DP device is a cpal device named
`bluez_output.<MAC>.a2dp_sink` (Linux) or a WASAPI endpoint (Windows).

| Method | Route | Description |
|---|---|---|
| GET | `/api/bluetooth/status` | `{available, version, management, os, adapter_on, adapter_state, scanning, devices, found, bt_outputs, log, error}` — `adapter_state` (#1107) = `on`, `off`, `blocked`, `hard_blocked`, `absent` or `unknown` (see below), `devices` = the devices BlueZ knows (`info`: paired/trusted/connected/A2DP), some only seen nearby: check `paired`, `found` = last scan, `bt_outputs` = BT audio outputs currently visible to cpal |
| POST | `/api/bluetooth/scan` | `{"on": bool}` — powers the adapter on first (`power on`, #542), then one-shot scan (~8 s window on), returns the fresh status with `found` |
| POST | `/api/bluetooth/pair` | `{"mac": "AA:BB:CC:DD:EE:FF"}` (400 if the MAC is malformed) — powers the adapter on first (#542) |
| POST | `/api/bluetooth/connect` | `{"mac": …}` — A2DP connection, powers the adapter on first (#542) |
| POST | `/api/bluetooth/disconnect` | `{"mac": …}` |
| POST | `/api/bluetooth/trust` | `{"mac": …, "trusted": bool}` — trusted devices are reconnected at startup when `bluetooth.auto_connect` |
| POST | `/api/bluetooth/remove` | `{"mac": …}` — forget the device |
| POST | `/api/bluetooth/output` | `{"mac": …}` — maps the MAC to the matching audio output (`bluez_output.<MAC>.a2dp_sink` on Linux, WASAPI endpoint matched by name on Windows), selects it on the engine and persists it exactly like `POST /api/audio/device` (400 if no BT output matches) |

`pair`, `connect`, `disconnect`, `trust` and `remove` wait for the answer of
BlueZ (#1107): 200 means done, 400 `{"error"}` that it was refused (with the
reason BlueZ gives) or got no answer within 45 s. A device seen by a scan is
soon forgotten: the error then says to put it in pairing mode and search again.
Without `bluetoothctl`, it names the package to install (`bluez`) or points to
the settings of the system. The reconnection at startup tries all the trusted
devices at once, and selects the preferred one only if it is connected.

### Adapter state and troubleshooting

Auris reads `bluetoothctl show` and, on Linux, `/sys/class/rfkill` (no `sudo`
needed). `adapter_on` is `true` only for `on`; for the last four states below,
`error` says what is wrong and scan, pair and connect answer 400 with the same
message.

| `adapter_state` | Meaning | What to do |
|---|---|---|
| `on` | the adapter is powered | nothing |
| `off` | powered off | nothing: scan, pair and connect power it on |
| `blocked` | the system blocks the radio (`PowerState: off-blocked`, or an rfkill soft block) | run `sudo rfkill unblock bluetooth` once on the machine. Auris never runs `sudo` and never unblocks the radio itself |
| `hard_blocked` | a physical switch or button blocks the radio (rfkill hard block) | turn the radio back on with it: `rfkill unblock` cannot lift it |
| `absent` | no controller (`No default controller available`) | check the adapter with `bluetoothctl list` |
| `unknown` | `bluetoothctl` got no answer (also the value when `available` is `false`) | check `systemctl status bluetooth` |

BlueZ versions that print no `PowerState` line (5.66 and 5.72 by default) leave
the block to rfkill. `show` does not name the adapter it describes, so with
several Bluetooth adapters a block is only reported when all of them are
blocked; scan, pair and connect still say it when `power on` is refused.

## "Play here" (browser output)

| Method | Route | Description |
|---|---|---|
| POST | `/api/player/output` | `{ "mode": "local" \| "browser" \| "cast", "client"?: "<id>" }` — "Play here": the current browser becomes the audio output; the mode is **persistent** (`output_mode` in `config.toml`). With `client` (#668), only that open UI gets the `/ws/audio` stream (target not persisted) |
| GET | `/api/player/clients` | `{ "clients": [{ "id", "name" }], "target": "<id>" \| null }` — devices with an open UI (`/ws?client=<id>&name=<name>`) and the "Play here" target (#668) |
| WS | `/ws/audio` | binary stream: `audio_spec` text frame (JSON) then interleaved f32 LE PCM, post-gain (UI volume active); text messages below. `/ws/audio?client=<id>` says which device listens |

`PlayerState.output_mode` = `"local"`, `"browser"` or `"cast"`.

Text messages of `/ws/audio`:

| Message | Meaning |
|---|---|
| `{"type":"audio_mode","mode":"browser","status":"playing"}` | output mode and player status, once, on connection |
| `{"type":"audio_spec","sample_rate":44100,"channels":2}` | format of the PCM that follows: on connection when it is known, then each time a stream starts |
| `{"type":"audio_flush"}` | drop the sound received and not played yet (#1061) |
| `{"type":"audio_lag","skipped":12}` | the client reads too slowly: 12 pieces were skipped |

`audio_flush` is sent when a command cuts the sound: stop, pause, jump, next,
previous, another track or list, clearing the queue, a change of output during a
track. It is **not** sent when a track ends by itself, at the end of the queue,
when a source fails, on resume, on a change of volume, for a pause when nothing
plays, or for a jump on a live radio: what the client still holds must then be
heard. Only the "Play here" target receives it, or every client of `/ws/audio`
when there is no target; the Cast stream ignores it. A client that plays ahead
and ignores this message keeps playing old sound after a Stop or a Next.

## Chromecast (CastV2) output (#28)

Discovery is mDNS (`_googlecast._tcp.local.`, QU query from an ephemeral port so it
works even when 5353 is held by another service); manual add by IP is possible when
mDNS is blocked. The CastV2 channel is TLS to `host:8009` (self-signed cert accepted —
standard for Cast). Audio reuses the "Play here" path: the engine mutes the local DAC
and serves live s16le PCM on the **public** route below (like DLNA, the receiver sends
no credentials), then sends `LOAD` (`streamType: LIVE`, `audio/L16; rate=…; channels=2`)
to the Default Media Receiver (`CC1AD845`); a format change re-LOADs the stream.

| Method | Route | Description |
|---|---|---|
| GET | `/api/cast/devices` | `{available, scanning, devices[], active, log, error}` — `devices[]` = `{id, name, host, port, model, txt}` |
| POST | `/api/cast/scan` | `{"on": bool}` — one-shot mDNS scan |
| POST | `/api/cast/add` | `{"host": "192.168.1.50[:8009]", "name"?, "port"?}` — manual add (`id = manual:<host>:<port>`), 400 on invalid address |
| POST | `/api/cast/connect` | `{"id": …}` — opens the CastV2 channel to the device |
| POST | `/api/cast/disconnect` | closes the channel |
| POST | `/api/cast/output` | `{"id": …}` — casts on this device: engine switches to `OutputMode::Cast`, `LOAD` is sent, persisted as `audio_device="cast:<name>"` + `output_mode="cast"` |
| POST | `/api/cast/stop` | STOP on the media session, channel closed, back to the local DAC (`output_mode="local"`) |
| GET | `/cast/stream` | **public** live PCM stream (`audio/L16; rate=…; channels=2`, chunked) fetched by the receiver |

`cast.enabled` in `[settings]` gates discovery and the `/api/cast/*` routes.

## Share links (v0.6)

| Method | Route | Description |
|---|---|---|
| GET | `/api/shares` | active links, each with its `url` (`/share/<token>`) |
| POST | `/api/shares` | `{kind: "track"\|"album"\|"playlist", id, expires_in_secs?}` → 201 + link; unknown resource → 400 |
| DELETE | `/api/shares/{token}` | revokes the link (404 if unknown) |
| GET | `/api/public/shares/{token}` | public JSON: metadata + tracks with `stream_url` |
| GET | `/share/{token}` | public mini HTML page à la Nova (built-in audio player, track list) |
| GET | `/share/{token}/stream` | audio stream of a "track" link (Content-Type per extension): always `200` with the whole file, sent piece by piece (#990); `Range` is ignored (#1066) |
| GET | `/share/{token}/stream/{track_id}` | stream of a track from an "album"/"playlist" link (404 if out of share) |
| GET | `/share/{token}/cover/{track_id}` | cover of a track of the link, any kind (`image/jpeg`, `Cache-Control: no-store`; 204 without a stored cover, 404 out of the share or for an unknown, revoked or expired link). `cover_url` of the public JSON points here (#1111) |

Expired links are purged on read; the factory reset deletes them (stored in
the library). "Share" buttons: player bar (current
track), album page, playlist detail; management in Settings > Sharing.

## Subsonic API (server — #79, #103, #840, #1086)

`GET|POST /rest/{method}[.view]`, protocol 1.16.1 with the OpenSubsonic envelope
(`type: "auris"`). Answers are XML by default, JSON with `f=json`, JSONP with `f=jsonp` and
`callback` (only on a server with an access token); a `POST` may send its parameters as a form.
Application errors are HTTP 200 with `status:"failed"`; a missing cover is a 404. Authentication:
open when no access token is configured; otherwise the token is the password and any
standard form is accepted — `p=<token>`, `p=enc:<hex of token>`, `t=md5(token + s)` with
`s=<salt>` (token mode), `access_token=<token>` or `Authorization: Bearer <token>` (a raw `t=<token>` still works).
Anything else answers error 40. `getOpenSubsonicExtensions` needs no credentials.

Switched off (`network.subsonic_server`, #1087), every `/rest` call, `getOpenSubsonicExtensions`
included, is refused before anything is read or written: HTTP 200, `status:"failed"`, error 0
`The Subsonic API is switched off on this server`, in the requested format.

### Web pages of other sites

Without an access token, anyone on the network can call this API, and so could a page of any site
open in a browser at home. Auris therefore refuses, with a 403 and error 50, a request whose
`Origin` is another host (the rule of the REST API, #589) and one that carries
`Sec-Fetch-Site: cross-site` (a picture or a link of that page: a GET without `Origin`). Native apps
send neither.

- **Not covered**: browsers send `Sec-Fetch-Site` only over HTTPS and to `localhost`. On a plain
  `http://` address of the local network, a picture whose address is `/rest/deletePlaylist?id=…`
  comes without any of these headers, and Auris cannot tell it from an app. The page cannot read the
  answer, but the call is made. **Set an access token**: a page does not know it.
- With an access token, the token alone decides, wherever the request comes from. A desktop app that
  is a web page inside, and sends its own `Origin`, needs one.

### Methods

| Domain | Methods |
|---|---|
| Server | `ping`, `getLicense`, `getMusicFolders` (one folder), `getScanStatus`, `startScan`, `getUser`, `getOpenSubsonicExtensions` |
| Browsing | `getGenres`, `getArtists`, `getArtist`, `getAlbum`, `getSong`, `getIndexes`, `getMusicDirectory`, `getSongsByGenre`, `getRandomSongs` |
| Lists and search | `getAlbumList`, `getAlbumList2`, `search2`, `search3`, `getSimilarSongs`, `getSimilarSongs2`, `getTopSongs` |
| Information | `getArtistInfo`, `getArtistInfo2`, `getAlbumInfo`, `getAlbumInfo2`, `getLyrics`, `getLyricsBySongId` |
| Media | `stream`, `download`, `getCoverArt`, `scrobble`, `getNowPlaying` (always empty), `getInternetRadioStations` |
| Kept by the user | `star`, `unstar`, `getStarred`, `getStarred2`, `setRating`, `getBookmarks`, `createBookmark`, `deleteBookmark`, `getPlaylists`, `getPlaylist`, `createPlaylist`, `updatePlaylist`, `deletePlaylist`, `savePlayQueue`, `getPlayQueue` |

Extensions: `formPost`, `songLyrics` version 1, and `transcodeOffset` when ffmpeg is installed.

**Not supported** (error 0 `Unknown method`): podcasts, shares, jukebox, videos and HLS, chat,
avatars, user management (`getUsers`, `createUser`, …; Auris has no accounts), changing radios or
cover art, `tokenInfo`, and the methods of the `playbackReport`, `transcoding`, `indexBasedQueue`,
`topSongsByArtistId` and `apiKeyAuthentication` extensions.

**Partial**: `getAlbumList` has no `highest` list (it answers the albums by name); `recent` and
`frequent` count the last 500 plays; `songLyrics` version 2 (words, translations) is not offered,
`enhanced=true` gets the answer of version 1; `getCoverArt` ignores `size`; `ifModifiedSince` is
ignored.

### Lyrics, information, similar and top songs

- Lyrics are those of the tags, as indexed by the last scan: nothing is asked to lyrics services.
  LRC text gives synchronised lines (`start` in milliseconds). Without lyrics the list is empty.
- `getArtistInfo(2)` and `getAlbumInfo(2)` answer at once from what Auris already knows (biography,
  MusicBrainz id, picture found by the web interface, similar artists of a recent mix): an app can
  ask them for the whole library. An empty answer is normal. Pictures are public addresses, and
  only sent while `metadata_discovery` is on.
- `getSimilarSongs(2)` is the instant mix of Auris, from a song, album or artist: songs of the
  library only. MusicBrainz is asked for similar artists when it and `metadata_discovery` are on.
- `getTopSongs` lists the songs of the artist that were played (in the last 500 plays) or rated,
  the most played first.

### Ratings, bookmarks, radios

- `setRating` takes a song, album or artist id and `rating` 0 to 5 (0 removes it); it comes back
  as `userRating`.
- One bookmark per song; `deleteBookmark` answers ok when there is none.
- Ratings, bookmarks and the queue of the apps are part of the backup, the restore and the factory
  reset.
- `getInternetRadioStations` lists the radios of Auris (favorites, built-in, radio sources), read
  only.

### ReplayGain, size and bit rate

Each song has `replayGain` with those of `trackGain`, `albumGain` (dB), `trackPeak` and `albumPeak`
that the tags of the file have; it is empty without them. The `R128_*` gains of Opus are sent at the
level of ReplayGain (+5 dB). The tags of DSD files are not read for it. These values are for the
apps: the player of Auris does not use them.

`size` is in bytes. `bitRate` is an average, the size divided by the length: a large picture in the
file raises it.

These values are read by a scan. After an update from a version without them, scan the library once
(`startScan`, or the scan button of the web interface): a normal scan reads every file again.

### Streams and covers

`getCoverArt` takes a song, album or artist id and sends the picture as stored, with its real type.

`download` always sends the file as it is. So does `stream`, piece by piece (#990), unless `format`
(`mp3`, `opus`, `aac`), `maxBitRate` or `timeOffset` ask for a conversion by ffmpeg; `format=raw`, or
a limit the file already respects, keeps the original. A converted stream has no `Content-Length`
and ignores `Range`. The server converts at most one song per processor core but one (2 to 8 at
once); a client waits 5 s for a place, then gets the original (503 with `timeOffset`). Without
ffmpeg, the original is sent.

A client that reads nothing for 10 s (an app on pause) gives its place to others. When it reads
again, it gets the rest of its song, after waiting for a free place if there is none. At most 8
clients can be on pause, for one hour each; past that, the longest pause ends and the connection is
cut with an error: the app has to ask for the song again.

The original file:

| Request | Answer |
|---|---|
| no `Range`, or an invalid or multiple one (ignored) | `200`, the whole file, `Content-Length`, `Accept-Ranges: bytes` |
| `Range: bytes=0-99`, `bytes=100-` or `bytes=-100` | `206`, that part, `Content-Range: bytes <first>-<last>/<size>`, `Content-Length` of the part |
| range outside the file | `416`, empty, `Content-Range: bytes */<size>` |
| radio or line input: no end | `200` without `Content-Length` nor `Accept-Ranges`, `Range` ignored, until the client leaves |
| unknown track, or a file that cannot be opened | error 70 in the JSON envelope |

A file cut while it is being sent ends the connection with an error: the client must not take what it
received for the whole file.

`getAlbumList` answers under `albumList`, `getAlbumList2` under `albumList2`. The `albumId`,
`parent` and `artistId` of a song and the `artistId` of an album are ids that `getAlbum` /
`getArtist` accept; they are absent when the library has no such entry (track played outside a
scan, artist who is never an album artist). `created` is an ISO 8601 date: when the track was
first indexed (a rescan keeps it), and for an album the date of its earliest indexed track (absent
when no track matches the album).

Writes: `scrobble` (several `id`, each with its `time` in milliseconds; a play sent late takes its
place in the history); `savePlayQueue` (the queue of the apps, never the one Auris plays);
`star` / `unstar` (`id`, `albumId`, `artistId`, each repeatable);
`createPlaylist` (`name`, repeated `songId`; with `playlistId` it replaces the content);
`updatePlaylist` (`playlistId`, `name`, repeated `songIdToAdd` and `songIndexToRemove`, indexes in
the list as the server has it before the change; `comment` and `public` are ignored); `deletePlaylist` (`id`). Favorites are
listed by `getStarred` / `getStarred2` and carry `starred`, always `1970-01-01T00:00:00Z` because
Auris does not store the date. For the favorite and playlist writes: 10 = missing parameter, 70 =
unknown id (nothing is written), 50 = content of a smart playlist; every method answers 70 for an
unknown id, `scrobble` included, even with `submission=false`.

```bash
curl 'localhost:3000/rest/ping.view?f=json&u=me&p=secret'

curl 'localhost:3000/rest/search3.view?f=json&query=daft&songCount=10'

curl -o track.flac 'localhost:3000/rest/stream.view?f=json&id=<track_id>'
```

## MPD server (line protocol, dedicated port — #80)

`TCP 0.0.0.0:6600` (switch `network.mpd_server`, port `mpd_port` in `config.toml`): the
[protocol](https://mpd.readthedocs.io/en/stable/protocol.html) of MPD 0.24 for apps such as
M.A.L.P. or Cantata, and for [Home Assistant & Music Assistant](home-assistant.md).
When `system.access_token` is configured, each connection must send `password <token>` before
any command other than `password` or `close`, also inside a list of commands (`ACK [4@0]` before,
`ACK [3@0]` on a wrong password).

**What works** (#1096)

| Topic | Commands |
|---|---|
| Connection | `password`, `ping`, `close`, `commands`, `notcommands`, `command_list_begin`, `command_list_ok_begin`, `command_list_end`, `idle`, `noidle`, `tagtypes` (`all`, `clear`, `enable`, `disable`, `reset`, `available`), `protocol` |
| Playback | `play`, `playid`, `pause`, `stop`, `next`, `previous`, `seek`, `seekid`, `seekcur` (`+5` / `-5` from where the song is), `setvol`, `volume`, `getvol`, `repeat`, `random`, `single` (`oneshot` too), `crossfade` (12 s at most), `replay_gain_mode` (`off` and `track`: the loudness setting), `replay_gain_status`, `status`, `currentsong`, `stats`, `clearerror` |
| Queue | `add`, `addid`, `clear`, `delete`, `deleteid`, `move`, `moveid`, `swap`, `swapid`, `shuffle`, `playlistinfo`, `playlistid`, `playlistfind`, `playlistsearch`, `plchanges`, `plchangesposid`; ranges `START:END` where MPD takes them |
| Library | `find`, `search`, `findadd`, `searchadd`, `count`, `searchcount`, `list`, `lsinfo`, `listall`, `listallinfo`, `listfiles`, `update` and `rescan` (both start the scan of Auris, of one source or of all; a source without files, such as a radio or a streaming service, is refused) |
| Playlists | `listplaylists`, `listplaylist`, `listplaylistinfo`, `playlistlength`, `load`, `save` (`create`, `append`, `replace`), `rm`, `rename`, `playlistadd`, `searchaddpl`, `playlistdelete`, `playlistmove`, `playlistclear`; ranges and positions where MPD takes them |
| Covers | `albumart`, `readpicture`, `binarylimit` |
| Outputs and others | `outputs`, `enableoutput`, `disableoutput`, `toggleoutput`, `decoders`, `urlhandlers`, `channels`, `listpartitions`, `partition default`, `listmounts` |

- **Songs**: `file`, `Last-Modified`, `Added`, `Format`, `Artist`, `AlbumArtist`, `Album`, `Title`,
  `Track`, `Disc`, `Date`, `Genre` (one line each), `Composer`, `Label`, `MUSICBRAINZ_TRACKID`, `Time`
  and `duration`, where Auris knows them. Values are never escaped; a line break becomes a space.
  `Last-Modified` appears after the next scan of a library indexed by an older version. The other
  tags of MPD can be asked for: `ArtistSort` and the like read the plain name, the rest is empty.
- **Filters**: `TYPE VALUE` pairs, or `((Album == "x") AND (!(Artist contains "y")))` with `==`,
  `!=`, `contains`, `starts_with`, their `!` form and their `_cs` / `_ci` form, and `any`, `file`,
  `base`, `added-since`; then `sort [-]TYPE`, `window START:END` and `group TYPE` (`list` and
  `count`; `list` refuses a tag named twice, as MPD). `find` is exact, `search` ignores case and accents.
- **Folders** are one tree, `<name of the source>/<path>`, of the tracks of the library: a name
  given by any answer can be sent back. The addresses `src://<id>/<path>` are still accepted.
- **`idle`** answers when something changes: `database`, `update`, `stored_playlist`, `playlist`,
  `player`, `mixer`, `output`, `options`. What changes between two `idle` is told by the next one.
- **Queue**: `Id` is a number that an entry keeps while it is in the queue; `playlist` in `status`
  is another number after each change, and `plchanges` answers the whole queue when it differs.
- **Playlists** are those of the web page and of Subsonic. When several have the same name, the
  oldest keeps it and the others are shown as `Name (2)`, `Name (3)`. A new name has no `/`; one given in the web page may, and is shown with `∕` (U+2215) instead.
  The songs of a smart playlist cannot be edited (`ACK [4@0]`), but it can be renamed and removed.
  A song that is not in the library (a radio, a file not scanned yet) enters it when it is saved in a
  playlist, as from the web page.
- **Covers**: both commands send the picture that Auris found in the file, else the one of its
  album. A piece has 8,192 bytes, or what `binarylimit` allows, 256 KiB at most. Nothing is looked for on the network.
- **Limits**: 64 KiB for a line, 2 MiB or 16,384 commands for a list, 100 clients at once: past one
  of them the connection closes. A client that neither waits in `idle` nor sends anything for
  60 seconds is disconnected. As in MPD, a line that does not start with a lowercase letter (an
  HTTP request from a web page) closes the connection.

**What does not work**

- A picture that is only a file beside the songs (`cover.jpg`) is not sent.
- `=~` (regular expressions) and `modified-since` in filters; `prio`, `rangeid`, `addtagid`, `mixrampdb`,
  `mixrampdelay`, stickers, messages between clients, mounts, partitions other than `default`.
- `consume 1` is refused: Auris keeps what it played.
- `status` has no `bitrate`, and folders have no `Last-Modified`.
- A track without tags is `Artiste inconnu` / `Album inconnu` where MPD gives no tag.

**Switch and port** (#1087). The switch acts without a restart: off closes the port and ends the
open connections, on opens it again. `mpd_port = 0` still means off; switching MPD on then writes
`6600`. Written by hand, `0` waits for the next start or `auris reload`, and saving another
setting leaves it alone. Switching MPD off keeps the port in `config.toml`, so a version older than the switch opens
it again. A changed port number takes effect at the next start. When another program holds the
port, `GET /api/music-apps` and Settings say so: free it, then switch MPD off and on.

```bash
printf 'status\nplaylistinfo\nplay 0\n' | nc <ip> 6600
```

## WebSocket `/ws`

Upgrade connection → the UI immediately receives `{"type":"state","payload":{...}}`,
then on every change:

```json
{"type": "state",  "payload": { /* PlayerState */ }}
{"type": "queue",  "payload": [ /* Track[] */ ]}
{"type": "error",  "payload": {"message": "..."}}
{"type": "scan",   "payload": { /* ScanStatus */ }}
```

With `/ws?queue_rev=N`, the client receives the queue only when it changed, inside
the `state` message: see [Light state](#light-state-queue_rev). Adding a list or a
folder is one edit: one `queue` message, not one per track (#1023).

## Examples

```bash
# play a file from the NAS
curl -X POST localhost:3000/api/player/play -d '{"uri":"src://<source_id>/Flac/album/track01.flac"}' -H 'Content-Type: application/json'

# set the volume
curl -X POST localhost:3000/api/player/volume -d '{"volume": 65}' -H 'Content-Type: application/json'

# add a NAS
curl -X POST localhost:3000/api/sources -H 'Content-Type: application/json' -d \
  '{"id":"nas","name":"NAS","kind":"smb","host":"192.168.1.10","share":"music","user":"u","password":"p","base_path":"","enabled":true}'
```
