# ADR-0002 — 100 % Rust, no compiled C dependencies

- Status: accepted
- Date: 2026-11-24

## Context

Targets: Raspberry Pi (aarch64), Linux, macOS, Windows. Cross-compilation
(aarch64-linux from x86_64, Windows from Linux in CI) fails as soon as a
dependency compiles C (ring, aws-lc, bundled rusqlite...).

## Decision

No crate requiring a C compiler:
- TLS via `native-tls` (SChannel/SecureTransport/system OpenSSL)
- embedded `sled` database (not rusqlite)
- pure Rust SMB2/3 (`smb2`), HTTP via `reqwest` + `native-tls`
- `self_update` update with `native-tls` features (not rustls/ring)

Rule for any new dependency: check its dependency tree
(`cargo tree`) before adding it.

## Consequences

- + reproducible build on the 5 targets in CI without a C toolchain
- − system TLS = OS dependency (accepted: maintained OSes)
- − no SQLite (sled is enough for a local index)
