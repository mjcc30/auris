# Home Assistant & Music Assistant (#110)

Auris exposes an **MPD server** (line protocol, `TCP 0.0.0.0:6600` by default,
config `mpd_port` / `AURIS_MPD_PORT`), switched on or off in **Settings → Music apps**.
Home Assistant and Music Assistant natively consume this protocol: no extension to install on
the Auris side, just leave the server on and declare it on the client.

## Home Assistant (built-in MPD integration)

```yaml
# configuration.yaml
media_player:
  - platform: mpd
    host: <auris-ip>
    port: 6600
    name: Auris
```

Then restart HA. The `media_player.auris` entity exposes:

| HA feature | MPD command used | Status |
|---|---|---|
| play / pause / stop | `play`, `pause`, `stop` | OK |
| next / previous | `next`, `previous` | OK |
| volume (0–100) | `setvol` | OK |
| seek | `seek` | OK |
| current track (title, artist, album, duration, position) | `currentsong`, `status` | OK |
| queue | `playlistinfo` | OK |
| play media (`play_media`, uri `src://...` or path) | `clear` + `add` + `play` | OK |
| browse the library | `lsinfo`, `listplaylists`, `listplaylistinfo`, `find` | OK |

> HA cannot switch the output over MPD: to choose the active output
> (local DAC vs "Play here" in the browser), use Music Assistant
> (below) or the Auris UI.

## Music Assistant (MPD provider)

Music Assistant consumes the same MPD server and goes further (output selection, covers, advanced queue):

1. **Settings → Providers → Add provider → MPD**
2. `host: <auris-ip>`, `port: 6600`
3. The player appears in MA with play/pause/volume/seek, current track,
   MPD playlists (`listplaylists`/`load`) and **outputs** (`outputs`:
   `0` = local DAC, `1` = browser — `enableoutput`/`toggleoutput`).

Commands used by MA and supported: `status`, `currentsong`,
`playlistinfo`, `play`, `pause`, `stop`, `next`, `previous`, `seekcur`
(absolute or relative `+5`/`-5`), `setvol`, `clear`, `add`, `move`/`moveid`,
`load`, `outputs`, `enableoutput`, `disableoutput`, `toggleoutput`.

## Security

- Without `system.access_token`, the MPD port listens on `0.0.0.0:6600` without authentication: **do not expose it on the Internet**. Restrict it to the LAN
  (firewall) or bind it to `127.0.0.1` behind a tunnel/VPN.
- When `system.access_token` is set, every MPD connection requires `password <token>` (set `password:` in Home Assistant's MPD config or in Music Assistant).
- In a container (Docker, #109): publish the port locally only
  (`ports: ["127.0.0.1:6600:6600"]`) or let HA/MA go through Docker's
  internal network.

## Troubleshooting

```bash
printf 'status\ncurrentsong\noutputs\n' | nc <auris-ip> 6600
# must answer key: value pairs terminated by OK, greeting "OK MPD 0.24.0"
```

- `ACK [5@0] {command}` = unknown command (update Auris).
- `ACK [50@0]` = unknown index/id in the queue.
- If HA sees nothing: check in **Settings → Music apps** that the MPD server is on and that no
  other program holds its port, and that the firewall allows 6600 between HA and Auris.
