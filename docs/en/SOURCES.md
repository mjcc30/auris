# Sources, browsing & import/export

Auris reads (and writes) from several source types, all browsable from the
**Browse** tab of the UI.

## Source types

| Kind | Fields | Playback | Write (copy to) |
|---|---|---|---|
| `local` | `path` (local folder, e.g. mounted NTFS) | yes | yes |
| `usb` | `path` (removable drive) | yes | yes |
| `smb` | `host`, `share`, `user`, `password`, `base_path?` (NAS) | yes | yes |
| `http` | `base_url?` (m3u/m3u8 or direct file) | yes | no |
| `upnp` | `url` (discovered DLNA server) | yes | no |
| `radio` | `url` (web radio stream) | yes | no |
| `archive` | — (Internet Archive, free audio, no account — #84) | yes | no |
| `deezer` | — (30 s previews, keyless public API — #85) | yes (30 s) | no |
| `jamendo` | `client_id?` (free, developer.jamendo.com — #86) | yes (CC) | no |
| `youtube` | — (`yt-dlp` binary: `AURIS_YTDLP` env or PATH — #87) | yes (bestaudio) | no |
| `qobuz` / `tidal` | personal credentials (#25) | yes | no |
| `linein` | `device?` (live audio input — #75) | yes | no |

- **USB**: the "Detect USB drives" button (`GET /api/usb/devices`) lists the
  removable mounts known to the OS (`/media`, `/run/media`, `/mnt` on Linux,
  `/Volumes` on macOS, drive letters on Windows except the system disk). You
  can also type the path manually.
- Sources are **persisted** in `<data-dir>/config.toml` on every
  add/remove/toggle (`POST`/`DELETE`/`PATCH /api/sources`).
- A duplicate `id` is rejected (HTTP 400).
- **SMB / NAS**: leave `user` empty = "guest" connection, often read-only. If
  the NAS answers "session guest" although you entered a username, the
  username/password pair was refused (`map to guest = bad user` on the Samba
  side): check the account on the NAS, that the SMB service is running and
  that port 445 is open (`Test-NetConnection 192.0.2.129 -Port 445` on
  Windows). The share must also grant rights to that user in its permissions.

## Source health (dots)

Each source has a status dot in the sidebar and in the **Sources** view:

- **green** = OK (probe succeeded; hover shows the latency, e.g. "OK 87 ms")
- **amber** = slow (probe succeeded but > 2 s)
- **red** = down / unavailable (hover = error detail, e.g. "connection refused")
- **gray** = never tested; dimmed if the source is disabled

The probe runs automatically when a source is added, and when clicking the
heart "Test source" button in the Sources view. The state is persisted in
`<data_dir>/source_health.json` and exposed via `GET /api/sources/health`.

## Step-by-step guide: add and use a source

All sources are added from **Sources → "Add a source"** (tabs at the top of
the modal; the button shows "Adding…" while validating, and any error is
displayed inside the modal).

![Add-source modal](../assets/screenshot-sources-add-modal.png)

### Local folder / USB key
**Local folder** tab (or **USB** + "Detect USB drives") → folder path → name →
"Add source".

### NAS (SMB/CIFS)
**NAS (SMB/CIFS)** tab: NAS IP address, share name, then username / password
(leave empty = guest access, often read-only). See the network tips below
(port 445, `map to guest = bad user`…).

### Radio, HTTP URL, UPnP/DLNA, Line-in
- **Radio**: stream URL (direct m3u file, or a page from which the stream is
  extracted).
- **HTTP URL**: optional base URL (m3u/m3u8 or direct file).
- **UPnP/DLNA**: automatic SSDP discovery (refresh button in the sidebar,
  "UPnP servers" section) or manual description URL
  (`http://<ip>:<port>/desc.xml`).
- **Line-in**: live audio input (Line-in, optical, HDMI eARC, "Stereo Mix" /
  VB-Cable loopback on Windows) played live, "LIVE" badge.

### Internet Archive (archive.org) — free music, no account
**Internet Archive** tab: no field to fill. In **Browse**, the root offers
**Popular / Recent / Search**; each item is a folder listing its audio files,
playable one by one (seekable HTTP). Search: global search bar at the top of
the window → "External sources" results, or `search/<query>` path in Browse.
Download: right-click menu on a track → **Download** (copies to the
"Downloads" folder of a local source, then rescan) or **Download (ZIP)**.

### Deezer — full tracks by matching, no account or key
**Deezer (30 s)** tab: no field. The root = worldwide top chart; search via
the global search bar ("External sources" results). Playback looks for a
full-length copy of the track on the streaming sources, the same way as a
Spotify track (title, artists, duration; order of *Sources → stream order*,
#666), and plays the 30 s MP3 `preview` of the public `api.deezer.com` API
when no reliable copy is found. No Deezer DRM is touched and no account is
needed. Adding may seem "slow": a network probe runs immediately (health
dot), and the first playback waits for the API response and the search. The
displayed title ("Artist — Title") comes from Deezer metadata.

### Jamendo (Creative Commons)
Full CC music. **Jamendo (CC)** tab + a free `client_id`: on
https://developer.jamendo.com, create a **free application** (it provides the
`client_id`). The `client_secret` is **not** required — the API is public
read-only — and a plain www.jamendo.com listener account is **not enough**.

### YouTube (via the `yt-dlp` binary)
1. **Install `yt-dlp`**: `winget install yt-dlp` (Windows), `brew install yt-dlp`
   (macOS), `pipx install yt-dlp` (Linux), or download the `yt-dlp.exe` /
   `yt-dlp` binary from https://github.com/yt-dlp/yt-dlp/releases.
2. **If the binary is not on the PATH**: set the `AURIS_YTDLP` environment
   variable (e.g. `AURIS_YTDLP=C:\Tools\yt-dlp.exe` on Windows,
   `export AURIS_YTDLP=/usr/local/bin/yt-dlp` on Linux/macOS), then restart
   Auris.
3. **Add the source**: Sources → **YouTube (yt-dlp)** tab → name → "Add
   source". If the binary is not found, the error shows in the modal
   ("yt-dlp binary not found — install it or set AURIS_YTDLP=…").
4. **Search**: global search bar at the top → "External sources" results
   (`ytsearch:` query), or `search/<query>` path in Browse. The source root =
   YouTube trending.
5. **Play**: click a result → `bestaudio` stream playback.
6. **Download**: context menu on the track → **Download** (copies the audio
   stream to the "Downloads" folder of a local source, playable offline).

### Qobuz / Tidal (personal accounts)
**Qobuz** (email + password + quality, or session token pasted via
"Connect" — #289) and **Tidal** (quality only) tabs — see #25/#290.
**Tidal** connects via **OAuth redirect** (the "Connect" button on the source
card, like Volumio): no credentials or token are ever typed into Auris; the
tokens are stored locally only (0600 file) and renewed automatically (refresh
token) — if the session expires, the card shows "Session expired" and the
button becomes "Reconnect". The Tidal source mirrors the tidal.com web
player navigation: root **Home** (flattened v2 feed + "Activity" social
feed entry), **Explore** (Explore, New, Top, Recommended videos, All videos,
Mix, Hi-Res) and **My collection** (Albums, Artists, Tracks, Videos, Mixes,
Playlists — own and favorite playlists with their folders) — #514.
Quality: Low (AAC 64) / High (AAC 320) / Lossless (FLAC 16/44.1) / Hi-Res
(24-bit FLAC, MQA) / "Best available" (Dolby Atmos included when the track
has one).

The Tidal OAuth flow needs a `client_id` from a free developer-portal app
(developer.tidal.com) — entered per source in the “Add a source” form, like
Jamendo (#516); there is no built-in default. Register the loopback
`redirect_uri` (`http://127.0.0.1:9095/callback`) on that app, otherwise
Tidal answers error 1005 (#512). After login Tidal sends the browser to that
address: it only reaches Auris when the browser runs on the Auris machine.
From another device, use “Paste a Tidal session token” instead (#540). Other optional
`tidal` source fields (config.toml): `auth_base`, `token_url` (default
`https://auth.tidal.com/v1/oauth2/token`), `oauth_redirect_host` (default
`127.0.0.1`), `oauth_port` (fixed callback port, default `9095`; a busy port
is an error) and `oauth_scope` (default `r_usr w_usr`).

#### Qobuz — play.qobuz.com parity (#510)
The Qobuz source root in **Browse** mirrors the web player:

- **Discover**: album sections (New releases, Best sellers, Most streamed,
  Editor's picks, Press awards, Ideal discography, Qobuzissims, Album of the
  week), **Followed releases** (new releases from followed artists and
  labels), **Qobuz playlists** (editorial, with a **Tags** filter).
- **Magazine**: **Stories** (Front page, News, Interviews, Hi-Fi, Panoramas,
  Videos, Other — non-playable articles, with cover) and **Press awards**
  (awarded albums per distinction).
- **Favorites**: the full personal library — Albums, Artists, Tracks,
  Playlists, Labels, Awards, Articles.
- **My playlists**: account playlists, shown as a list with
  `position. Artist — Title (duration)`, cover and Hi-Res format badge
  (folders that contain only audio open in list view, like play.qobuz.com).
  Albums, playlists, labels and awards show their cover (24 h backend
  cache).
- Global search also returns magazine articles.
- **Home**: when a Qobuz source is enabled, editorial rails appear under
  "Your sources" — Albums of the moment, Editor's picks, Magazine — Front
  page — with covers; clicking one opens the section in **Browse** (#83).


## Screenshots

![Browsing a source](../assets/screenshot-browse.png)

![Your sources and their health](../assets/screenshot-sources.png)

## Browsing the tree

- `GET /api/browse?uri=src://<id>/<folder>`: folder content
  (`{name, uri, is_dir, is_audio, size, format}`).
- `GET /api/browse/tree?uri=...`: recursive walk (audio files; if the URI is a
  file, it returns itself).
- Playing a whole folder: `POST /api/player/play {"uri": "src://..."}` or
  `POST /api/queue/add {"uri": ...}` — the folder is expanded into the queue.
- `src://` URIs accept raw spaces or percent-encoding (`%20`).

## Import / export

- **Copy between sources**: `POST /api/transfer/copy {"from": "src://nas/1970", "to": "src://usb/import"}`
  → `{files, bytes, dirs, errors}`. Recursive for folders. Rejected (400) if
  the destination is read-only (radio/HTTP/UPnP) or if the path contains `..`.
- **Export as ZIP**: `GET /api/export?uri=src://nas/1970&name=1970`
  (file, whole folder with covers, or album via
  `/api/library/albums/{id}/export`). "Stored" ZIP written in pure Rust (no C
  dependency), checked by `zipfile` in tests.

## Playlists

`GET/POST /api/playlists`, `GET/DELETE /api/playlists/{id}`,
`POST /api/playlists/{id}/play`. `POST /api/playlists {"name": ...}` without
`track_ids` saves the **current queue** (tracks outside the scan are indexed
on the fly so they can be replayed).
