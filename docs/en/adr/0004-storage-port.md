# ADR-0004 — Storage behind a port

- Status: accepted, SQLite is the default
- Date: 2026-12-31, amended 2027-01-02 (#1166)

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

The library is in SQLite, one file `library.sqlite`: write-ahead log synced at each commit, one connection that writes and two that
read, a checksum on each row, a full check at the opening, and a lock file against
a second Auris. The `sled` adapter stays for the library of an older Auris, and for
a disk where SQLite cannot be used.

### The conversion

It runs at the start that finds a `sled` library and no `library.sqlite`. Nothing
turns it off: going back to `sled` would show an old library, without the newer
favorites.

- **The old folder never changes.** `sled` writes in its folder as soon as it opens
  it, so a copy is read. The old folder is kept for two releases, and locked as long
  as Auris runs: a second Auris is refused, also an older one.
- **All or nothing.** Everything is made in `library-convert`, the user data first,
  then read back and compared. The last step renames a complete, synced file. After a
  stop at any moment, the next start begins again.
- **No room, or any error**: Auris says so in the log, goes on with `sled`, and tries
  again at the next start. It needs three times the size of the old folder, plus
  64 MB. The same when there is no old library and SQLite cannot make its file.
- **A disk that refuses the locks of SQLite**, as an SMB share does when the file is
  made: one connection without these locks, only if `library.lock` is really locked,
  and a warning. A disk with no locks at all: Auris stays on `sled`.
- **Several records of one address** become the one its address leads to. All that the
  user data names follows it.
- **A damaged record** keeps its id, its address and its place in the favorites and
  playlists: the next scan or play repairs it. The log says what could not be read,
  but not when the very end of the file is damaged: `sled` takes it for a write that
  was interrupted, and drops it in silence, with or without the conversion.
- **Once converted**, the old folder is not read again. An older Auris installed
  again opens it: the library is as it was before the conversion, without what was
  changed since. Back on the new one, the library is as the new one left it, without
  what the older one changed, and a warning says so. A factory reset deletes the old
  folder too. A `library.sqlite` that is damaged stops the start, as a
  damaged `sled` folder does: neither an empty library nor the old one in silence.

## Consequences

- + a database can be replaced without touching the library
- + an action is done entirely or not at all
- − about 50 operations to keep in step in each adapter
- − two adapters until `sled` is removed
- − a favorite added during a scan usually takes about 10 ms, but up to about 0.3 s
  in a typical scan on the SD card of a Raspberry Pi (1.1 s at the very worst seen).
  Smaller checkpoints did not help there: SQLite keeps its default, 1000 pages.
- No port for another technology until a second implementation is wanted.
