# ADR-0002 — Rust first, C code only by exception

- Status: accepted
- Date: 2026-11-24, amended 2026-12-31 (#1166)

## Context

Targets: Raspberry Pi (aarch64, armv7), Linux, macOS, Windows. The first version
of this decision refused every crate that compiles C, because it broke the cross
builds. Two facts changed since:

- `ring` compiles C on every target (#532), and the release builds install a C
  compiler for each of them;
- `sled` 0.34, the pure Rust database, loses changes it has confirmed and may not
  start after a damage, and has no stable successor.

## Decision

Prefer pure Rust. A crate that compiles C is allowed when all of this is true:

- no pure Rust crate meets the need;
- its C source comes with the crate: nothing to install on the user's machine;
- it builds for every release target;
- it is on this list: `ring` (TLS), SQLite (`rusqlite` with `bundled`, in
  `auris-store` only).

Any other one needs a new decision. What does not change:

- TLS of the sources and of the update via `native-tls`
  (SChannel/SecureTransport/system OpenSSL)
- pure Rust SMB2/3 (`smb2`)

Rule for any new dependency: check its dependency tree
(`cargo tree`) before adding it.

## Consequences

- + a widely used database that keeps what it confirms (see
  [ADR-0004](0004-storage-port.md))
- − one C compiler per target to build Auris
- − about 1.3 MB more in the program, and a longer build
- − C code is outside the memory safety of Rust
- − system TLS = OS dependency (accepted: maintained OSes)
