# Search bench (#630) — baseline for FTS5 (#631)

Run: `cargo bench -p auris-library --bench search`
(`BENCH_TRACKS=100000`, `BENCH_RUNS=7` by default; data in a temp dir, removed at the end).

## Method

- `synth.rs`: deterministic generator (xorshift, seed 42): 100 000 tracks, ~8 300 albums,
  600 artist names, 7 genres, accents (`été`, `Björk`). Same seed gives the same ids/titles.
  Unit tests: `cargo test -p auris-library --test synth_library`.
- Library filled through the public `upsert_track`, then for each query, 7 runs, median and min:
  - `search` (substring, `Library::search`) and `search_grouped` (BM25-lite + synonyms + trigrams,
    the one behind `/api/search`), **cold** (`invalidate()` before each call: reads and decodes
    the whole sled tree) and **warm** (memo hit; still clones all 100k tracks).
- `hits` differs between the two: `search_grouped` ORs the words and expands synonyms.

## Reference (current search on sled, before FTS5)

Windows 11, release profile, machine shared with 3 other build jobs (noisy: trust the order of
magnitude, re-measure on a quiet machine before comparing #631).

| case (ms, median of 7) | `love` | `midnight ocean` | `daft punk` | `été` | `lov` | `zzzzqq` (no hit) |
|---|---|---|---|---|---|---|
| `search` cold | 539 | 994 | 739 | 854 | 776 | 846 |
| `search_grouped` cold | 3100 | 2811 | 1272 | 1331 | 1339 | 2086 |
| `search_grouped` warm | 3243 | 1418 | 871 | 1229 | 741 | 943 |

Insert of 100k tracks: ~0.8 s. Takeaway: every search is a full scan, 0.5 to 3 s at 100k; the memo
does not help because the cost is the clone + scoring of all tracks, not the sled read.

## Limits

Synthetic titles (20 words) are less varied than a real library; no album/artist/playlist
cardinality tuning; single-thread timing, no warm-up of the OS page cache beyond the insert.
