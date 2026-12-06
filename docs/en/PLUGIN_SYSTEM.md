# Community plugin system

Goal: a Volumio-like ecosystem — anyone can add a source
(Qobuz, Tidal, Last.fm, radios), an output, a processing stage — **without
recompiling Auris and in any language**.

## Principles

1. **A plugin = an external process + a manifest.** The core launches the
   plugin binary, talks to it over **JSON-RPC 2.0 on stdio** (JSON lines), and never
   blindly trusts it (timeouts, capped sizes).
2. **Declarative.** `auris-plugin.toml` describes the plugin, its capabilities, its
   configuration (JSON schema) — the UI generates the settings form.
3. **AGPL v3-compatible license required** (the manifest must declare it).
4. **Community registry**: a `mjcc30/auris-plugins` repository with an
   `index.json`; one-command/API installation.

## Manifest `auris-plugin.toml`

```toml
[plugin]
id = "qobuz"
name = "Qobuz"
version = "0.2.1"
category = "source"            # source | output | metadata | ui
authors = ["Jean Dupont <jean@example.org>"]
license = "AGPL-3.0-only"      # must be AGPL-compatible
homepage = "https://github.com/jean/aurius-qobuz"
description = "Qobuz source (subscription required)"
min_auris = "0.4.0"

[install]
# binary asset or archive to download from the plugin's release
asset_url = "https://github.com/jean/auris-qobuz/releases/download/v0.2.1/plugin-linux-x86_64.tar.gz"
sha256 = "..."
bin = "auris-plugin-qobuz"    # binary launched by the core

[config_schema]                # auto form in the UI (JSON Schema)
type = "object"
properties = { token = { type = "string", title = "Qobuz token", "x-secret" = true } }
```

## Protocol (v1) — JSON-RPC 2.0 over stdio

The core sends requests, the plugin answers (one JSON line per message):

| Method | Role |
|---|---|
| `manifest.get` | returns the manifest (for verification) |
| `capabilities.list` | lists the declared capabilities |
| `source.browse` `{path}` | lists a folder (equivalent of `/api/browse`) |
| `source.open` `{uri}` → `handle` | opens a stream, returns a handle |
| `stream.read` `{handle, offset, len}` → bytes (base64) | range read |
| `stream.close` `{handle}` | closes |
| `metadata.enrich` `{uri}` | additional metadata (optional) |
| `output.push` / `output.set_volume` (category=output) | custom audio output |
| `ui.menu` (category=ui) | menu entries for the web UI |

Standard JSON-RPC error responses (`{"error":{"code":..,"message":..}}`).
Default timeout 10 s ; the process is killed if non-compliant (no valid JSON).

## Sandbox (v1)

- Child process with a cleaned environment (no core secrets), working directory
  `<data_dir>/plugins/<id>/`.
- No direct access to the core's sled database or network; the network is left
  to the plugin (it needs it) but logged (dns/logs) in debug mode.
- Max message size: 8 MB. A plugin that overflows is disabled.

## Lifecycle

`install` (download + verify sha256 + make executable) → `enable` →
`start` (process launched, `manifest.get` handshake) → `stop` → `disable` →
`uninstall`. The UI exposes all of this in **Settings → Plugins**.

## Categories

- `source`: provides music/metadata (e.g. Qobuz, Last.fm scrobble, radios).
- `output`: alternative audio output (e.g. Chromecast, AirPlay, Roon endpoint).
- `metadata`: enriches the library (lyrics, credits, HD covers).
- `ui` (v1.1): embedded web component in a sandboxed iframe (`sandbox="allow-scripts"`).

## Community registry + catalog API (#154)

The registry is an `index.json` served over HTTPS (default:
`https://raw.githubusercontent.com/mjcc30/auris-plugins/main/index.json`,
configurable in Settings → Plugins → "Registry URL"):

```json
{
  "version": 1,
  "updated_at": "2026-12-08T00:00:00Z",
  "plugins": [
    {
      "id": "qobuz", "name": "Qobuz", "version": "0.2.1",
      "category": "source", "authors": ["Jean Dupont"],
      "license": "AGPL-3.0-only", "homepage": "https://…", "description": "…",
      "asset_url": "https://…/plugin.zip",
      "sha256": "…64 hex chars…",
      "bin": "auris-plugin-qobuz"
    }
  ]
}
```

An `asset_url` ending in `.zip` is extracted as the plugin directory
(path-traversal entries are rejected); any other URL is a raw binary written
to `<plugin dir>/<bin>` and the manifest is generated from the entry.

API:

- `GET /api/plugins/catalog?refresh=true` — proxied registry with a local
  disk cache (`<data-dir>/plugin-catalog.json`, 1 h), 10 s timeout, 1 MB cap.
  `refresh=true` forces a re-fetch.
- `POST /api/plugins/{id}/install-from-catalog` — downloads the asset
  (HTTPS only, 256 MB cap), verifies the sha256, extracts/installs into
  `<data-dir>/plugins/<id>`, checks the manifest id/bin against the entry,
  then enables the plugin. Errors (404 unknown id, 409 already installed,
  sha256 mismatch…) are surfaced inline in the UI.

The UI exposes this as the **Catalog** tab of Settings → Plugins
(search + category filters, one-click install with progress and inline errors);
the **Installed** tab is unchanged.

## SDK

A Rust SDK (`auris-plugin-sdk`, crate coming) provides the stdio skeleton;
Python and Go examples will be provided in `examples/plugins/`.
