//! Scan progress reporting and parallel probing (#319): ScanStatus exposes
//! `total`/`phase`/`current`, and the concurrent probe loop keeps exact counts.

use std::sync::Arc;

use auris_core::Source;
use auris_library::{Library, ScanPhase, ScanStatus};
use auris_sources::SourcesManager;

fn write_test_wav(path: &std::path::Path, secs: u32) {
    let rate = 44100u32;
    let frames = rate * secs;
    let data_len = frames * 2 * 2;
    let mut w = Vec::new();
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + data_len).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16u32.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes());
    w.extend_from_slice(&2u16.to_le_bytes());
    w.extend_from_slice(&rate.to_le_bytes());
    w.extend_from_slice(&(rate * 4).to_le_bytes());
    w.extend_from_slice(&4u16.to_le_bytes());
    w.extend_from_slice(&16u16.to_le_bytes());
    w.extend_from_slice(b"data");
    w.extend_from_slice(&data_len.to_le_bytes());
    for i in 0..frames {
        let v =
            ((i as f32 * 440.0 * 2.0 * std::f32::consts::PI / rate as f32).sin() * 8000.0) as i16;
        w.extend_from_slice(&v.to_le_bytes());
        w.extend_from_slice(&v.to_le_bytes());
    }
    std::fs::write(path, w).unwrap();
}

fn unique_tmp(tag: &str) -> std::path::PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!("auris-{tag}-{}-{nanos}-{n}", std::process::id()))
}

fn wait_scan_done(lib: &Library) {
    for _ in 0..400 {
        if !lib.scan_status().running {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    panic!("scan toujours en cours apres 20 s");
}

fn setup(n_files: usize) -> (std::path::PathBuf, Library, String) {
    let root = unique_tmp("scanprog");
    let base = root.join("music");
    for i in 0..n_files {
        let dir = base.join(format!("Album {i}"));
        std::fs::create_dir_all(&dir).unwrap();
        write_test_wav(&dir.join(format!("t{i}.wav")), 1);
    }
    let src = Source::new_local("test", base.to_str().unwrap());
    let id = src.id.clone();
    let mgr = Arc::new(SourcesManager::new(vec![src]).unwrap());
    let lib = Library::open(&root.join("db"), mgr).unwrap();
    (root, lib, id)
}

#[test]
fn scan_status_default_serializes_total_phase() {
    let v = serde_json::to_value(ScanStatus::default()).unwrap();
    assert_eq!(v["running"], false);
    assert_eq!(v["total"], 0);
    assert_eq!(v["phase"], "idle");
    assert_eq!(v["scanned"], 0);
    assert!(v["current"].is_null());
}

#[test]
fn scan_phase_roundtrip_lowercase() {
    assert_eq!(serde_json::to_value(ScanPhase::Collect).unwrap(), "collect");
    assert_eq!(serde_json::to_value(ScanPhase::Probe).unwrap(), "probe");
    assert_eq!(serde_json::to_value(ScanPhase::Done).unwrap(), "done");
    assert_eq!(serde_json::to_value(ScanPhase::Idle).unwrap(), "idle");
    let back: ScanPhase = serde_json::from_str("\"probe\"").unwrap();
    assert_eq!(back, ScanPhase::Probe);
}

#[tokio::test]
async fn scan_reports_total_phase_done() {
    let (root, lib, id) = setup(6);
    assert_eq!(lib.scan_status().phase, ScanPhase::Idle);

    lib.scan_source(&id).unwrap();
    wait_scan_done(&lib);

    let st = lib.scan_status();
    assert!(!st.running);
    assert_eq!(st.phase, ScanPhase::Done, "phase finale: {st:?}");
    assert_eq!(st.total, 6, "total: {st:?}");
    assert_eq!(st.scanned, 6, "scanned: {st:?}");
    assert_eq!(st.added, 6, "added: {st:?}");
    assert_eq!(st.errors, 0, "errors: {:?}", st.last_error);
    assert!(st.finished_at.is_some());
    assert_eq!(lib.track_count(), 6);

    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn scan_parallel_keeps_exact_counts() {
    // 24 files across subdirs: the concurrent probe loop must not lose updates.
    let (root, lib, id) = setup(24);
    lib.scan_source(&id).unwrap();
    wait_scan_done(&lib);

    let st = lib.scan_status();
    assert_eq!(st.errors, 0, "errors: {:?}", st.last_error);
    assert_eq!(st.total, 24);
    assert_eq!(st.scanned, 24);
    assert_eq!(st.added, 24);
    assert_eq!(
        lib.track_count(),
        24,
        "pistes indexees: {:?}",
        lib.tracks().len()
    );

    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn scan_all_reports_per_source_then_done() {
    let (root, lib, _id) = setup(3);
    lib.scan_all().unwrap();
    wait_scan_done(&lib);
    let st = lib.scan_status();
    assert_eq!(st.phase, ScanPhase::Done);
    assert_eq!(st.total, 3);
    assert_eq!(st.added, 3);
    assert!(!st.running);

    let _ = std::fs::remove_dir_all(&root);
}
