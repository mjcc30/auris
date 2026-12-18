//! Search bench on a synthetic library (#630). Reference for the FTS5 work (#631).
//!
//! `cargo bench -p auris-library --bench search` (env: `BENCH_TRACKS`, default 100000;
//! `BENCH_RUNS`, default 7). Prints the median and min of each query, in ms.
//! Cold = memo invalidated before the call (reads and decodes the whole sled tree);
//! warm = memo hit (the 10 s tracks memo still clones every track).

mod synth;

use auris_library::Library;
use auris_sources::SourcesManager;
use std::{sync::Arc, time::Instant};

fn env(k: &str, d: usize) -> usize {
    std::env::var(k)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(d)
}

fn measure(runs: usize, mut f: impl FnMut() -> usize) -> (f64, f64, usize) {
    let mut ms: Vec<f64> = Vec::new();
    let mut hits = 0;
    for _ in 0..runs {
        let t = Instant::now();
        hits = f();
        ms.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    ms.sort_by(|a, b| a.total_cmp(b));
    (ms[ms.len() / 2], ms[0], hits)
}

fn main() {
    let n = env("BENCH_TRACKS", 100_000);
    let runs = env("BENCH_RUNS", 7);
    let dir = std::env::temp_dir().join(format!("auris-bench-search-{}", std::process::id()));
    let mgr = Arc::new(SourcesManager::new(vec![]).unwrap());
    let lib = Library::open(&dir, mgr).unwrap();
    let t0 = Instant::now();
    for t in synth::synth_tracks(n, 42) {
        lib.upsert_track(&t).unwrap();
    }
    println!(
        "tracks={n} runs={runs} insert={:.1}s",
        t0.elapsed().as_secs_f64()
    );

    println!(
        "{:<34} {:>10} {:>10} {:>8}",
        "case", "median ms", "min ms", "hits"
    );
    for q in [
        "love",
        "midnight ocean",
        "daft punk",
        "été",
        "lov",
        "zzzzqq",
    ] {
        let (m, lo, h) = measure(runs, || {
            lib.invalidate();
            lib.search(q).len()
        });
        println!(
            "{:<34} {m:>10.1} {lo:>10.1} {h:>8}",
            format!("search cold  '{q}'")
        );
        let (m, lo, h) = measure(runs, || {
            lib.invalidate();
            lib.search_grouped(q, None).tracks.total
        });
        println!(
            "{:<34} {m:>10.1} {lo:>10.1} {h:>8}",
            format!("grouped cold '{q}'")
        );
        let _ = lib.search_grouped(q, None);
        let (m, lo, h) = measure(runs, || lib.search_grouped(q, None).tracks.total);
        println!(
            "{:<34} {m:>10.1} {lo:>10.1} {h:>8}",
            format!("grouped warm '{q}'")
        );
    }
    drop(lib);
    let _ = std::fs::remove_dir_all(&dir);
}
