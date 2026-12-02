# Security policy

## Reporting a vulnerability

**Do not create a public issue for a security vulnerability.**

Use the **Security → Advisories → "Report a vulnerability"** tab of
https://github.com/mjcc30/auris — disclosure is private and coordinated
(90 days to fix before publication).

## What Auris covers

- The binary and the Rust crates of the repository
- The web interface (REST API, WebSocket) exposed on the LAN
- The update system (integrity of downloaded binaries: SHA-256 checksums
  of release assets, verified by `self_update`; cryptographic signatures
  planned for v1.1 via Sigstore)
- The plugin system (a plugin is an external process: see
  [docs/en/PLUGIN_SYSTEM.md](docs/en/PLUGIN_SYSTEM.md) for the sandboxing)

## Deployment best practices

- By default, Auris listens on `0.0.0.0:3000` to be reachable from the LAN.
  On an untrusted network, restrict it: `auris serve --host 127.0.0.1` + SSH
  tunnel, or put a reverse proxy with authentication in front (v1.1 will add
  a native token).
- The `config.toml` file contains the NAS SMB credentials: it is created with
  `600` permissions (owner only). Never commit it.
- No telemetry: Auris only contacts your NAS and (if enabled) the GitHub
  API for updates.
