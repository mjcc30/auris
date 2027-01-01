# ADR-0004 — Storage behind a port

- Status: accepted
- Date: 2026-12-31 (#1166)

## Context

The library is stored with `sled`, and its types appear in 10 files of
`auris-library`. Replacing the database means editing the library itself, and an
action that writes in several places can be half done after a kill.

## Decision

A crate of its own, `auris-store`, stands between the library and the database.

- **The port** (`Store`, `View`, `Change`) holds one operation per need of the
  library, with the models of `auris-core`. No type of a database in a signature.
  An operation without a caller does not exist.
- **One change per action** of a person, or per batch of a scan. `commit` that
  answers `Ok` means on the disk. A change dropped before leaves nothing.
- **A view** is one picture of the library, however long it is read.
- **The error** is ours (`StoreError`): full disk, busy, damaged, read-only, newer
  version. A damaged record is told, never given as good.
- **The rules of the library** (grouping, search, what a scan does) stay outside.
- **One contract suite** runs for every adapter: same answers, kills, full disk,
  damaged file.
- CI refuses a database engine in any other crate (`auris-cargo-workspace`
  projection).

Auris uses the `sled` adapter, on the same folders as before, until its data is
converted. The one that replaces it is SQLite, one file `library.sqlite`:
write-ahead log synced at each commit, one connection that writes and two that
read, a checksum on each row, a full check at the opening, and a lock file against
a second Auris.

## Consequences

- + a database can be replaced without touching the library
- + an action is done entirely or not at all
- − about 50 operations to keep in step in each adapter
- − two adapters until `sled` is removed
- − a favorite added during a scan usually takes about 10 ms, but up to about 0.3 s
  in a typical scan on the SD card of a Raspberry Pi (1.1 s at the very worst seen).
  Smaller checkpoints did not help there: SQLite keeps its default, 1000 pages.
- No port for another technology until a second implementation is wanted.
