//! Start gate for remote streams slower than real time (#663).
//!
//! A FLAC from Archive.org needs ~1 Mbit/s: when the download is slower, a
//! fixed 2 s pre-roll runs dry and the output plays silence (skips). The gate
//! holds playback until the rest of the file can arrive before it is needed.

use std::sync::Arc;
use std::time::Duration;

use crate::SeekRead;
use crate::stream_cache::CacheReader;

/// Rate we trust for the rest of the download: network jitter margin.
const RATE_SAFETY: f64 = 0.8;
/// Below this the measured rate is noise (TCP slow start).
const MIN_MEASURE: Duration = Duration::from_millis(500);

/// Snapshot of a progressive download.
#[derive(Debug, Clone, Copy)]
pub struct Progress {
    pub downloaded: u64,
    pub size: u64,
    /// Bytes already on disk when the download started (resumed entry).
    pub started_at: u64,
    pub elapsed: Duration,
    /// Finished or failed: nothing more to wait for.
    pub done: bool,
}

/// Reads the live progress of a download.
pub type Probe = Arc<dyn Fn() -> Progress + Send + Sync>;

/// Progress handle of a stream still being cached, `None` for any other reader.
pub fn probe_of(reader: &dyn SeekRead) -> Option<Probe> {
    reader.as_any().downcast_ref::<CacheReader>()?.probe()
}

/// True when starting now cannot underrun: the bytes still to come arrive,
/// at the measured (derated) rate, within the track's duration.
pub fn safe_to_start(p: &Progress, duration_secs: f64) -> bool {
    if p.done || p.downloaded >= p.size {
        return true;
    }
    if p.elapsed < MIN_MEASURE || duration_secs <= 0.0 || duration_secs.is_nan() {
        return false;
    }
    let rate = p.downloaded.saturating_sub(p.started_at) as f64 / p.elapsed.as_secs_f64();
    let arriving = rate * RATE_SAFETY * duration_secs;
    p.downloaded as f64 + arriving >= p.size as f64
}

/// Blocks until `safe_to_start`, calling `tick` every `interval`. Returns
/// false when `tick` asks to abort (the track was stopped).
pub fn wait_for_safe_start(
    probe: &Probe,
    duration_secs: f64,
    interval: Duration,
    mut tick: impl FnMut() -> bool,
) -> bool {
    while !safe_to_start(&probe(), duration_secs) {
        if !tick() {
            return false;
        }
        std::thread::sleep(interval);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::time::Instant;

    fn progress(downloaded: u64, size: u64, secs: u64) -> Progress {
        Progress {
            downloaded,
            size,
            started_at: 0,
            elapsed: Duration::from_secs(secs),
            done: false,
        }
    }

    #[test]
    fn slow_download_is_not_safe_until_the_rest_can_arrive() {
        // 49.6 MB over 396 s needs 125 kB/s; the server gives 25 kB/s.
        let size = 49_600_000;
        assert!(!safe_to_start(&progress(250_000, size, 10), 396.0));
        // 40 s later: 1 MB down, 40 MB missing, 8 MB/396 s... still short.
        assert!(!safe_to_start(&progress(1_000_000, size, 40), 396.0));
        // Enough on disk that the remaining bytes fit in the duration.
        assert!(safe_to_start(&progress(42_000_000, size, 1680), 396.0));
    }

    #[test]
    fn fast_download_starts_after_the_measure_window() {
        let size = 49_600_000;
        assert!(!safe_to_start(
            &Progress {
                elapsed: Duration::from_millis(100),
                ..progress(5_000_000, size, 0)
            },
            396.0
        ));
        assert!(safe_to_start(&progress(10_000_000, size, 2), 396.0));
    }

    #[test]
    fn finished_or_failed_download_never_blocks() {
        let mut p = progress(0, 100, 0);
        p.done = true;
        assert!(safe_to_start(&p, 10.0));
        assert!(safe_to_start(&progress(100, 100, 0), 10.0));
    }

    #[test]
    fn unknown_duration_waits_for_the_download() {
        assert!(!safe_to_start(&progress(10, 100, 5), 0.0));
        assert!(!safe_to_start(&progress(10, 100, 5), f64::NAN));
    }

    #[test]
    fn resumed_entry_measures_only_new_bytes() {
        let mut p = progress(9_000_000, 10_000_000, 10);
        p.started_at = 9_000_000; // nothing new downloaded
        assert!(!safe_to_start(&p, 5.0));
    }

    #[test]
    fn wait_aborts_when_the_tick_says_stop() {
        let probe: Probe = Arc::new(|| progress(0, 100, 0));
        assert!(!wait_for_safe_start(&probe, 10.0, Duration::ZERO, || false));
    }

    #[test]
    fn wait_returns_once_the_probe_becomes_safe() {
        let calls = Arc::new(Mutex::new(0u32));
        let c = Arc::clone(&calls);
        let probe: Probe = Arc::new(move || {
            let mut n = c.lock().unwrap();
            *n += 1;
            progress(*n as u64 * 10, 100, 5)
        });
        assert!(wait_for_safe_start(&probe, 100.0, Duration::ZERO, || true));
    }

    /// Source slower than real time: the consumer decodes `chunk` bytes every
    /// `period`, the server delivers one every `delay` (> period). Returns how
    /// many times the consumer found nothing to read.
    fn play(gated: bool) -> usize {
        use crate::stream_cache::StreamCache;
        use std::io::{Cursor, Read, Seek, SeekFrom};

        struct Slow(Cursor<Vec<u8>>);
        impl Read for Slow {
            fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
                std::thread::sleep(Duration::from_millis(30));
                self.0.read(b)
            }
        }
        impl Seek for Slow {
            fn seek(&mut self, p: SeekFrom) -> std::io::Result<u64> {
                self.0.seek(p)
            }
        }

        let dir = std::env::temp_dir().join(format!("auris-progress-{}", uuid::Uuid::new_v4()));
        let cache = StreamCache::new(Some(dir.clone()));
        let chunks = 20usize;
        let body = vec![7u8; chunks * 64 * 1024];
        let mut reader = cache
            .open_with_direct("slow-flac", Box::new(Slow(Cursor::new(body))), None, false)
            .unwrap();
        let probe = probe_of(reader.as_ref()).expect("progressive reader");
        // The track plays for 200 ms: 10 ms per 64 kB chunk.
        if gated {
            assert!(wait_for_safe_start(
                &probe,
                0.2,
                Duration::from_millis(5),
                || true
            ));
        }
        let mut stalls = 0;
        let mut buf = vec![0u8; 64 * 1024];
        let mut read = 0usize;
        let start = Instant::now();
        while read < chunks * 64 * 1024 {
            let due = start + Duration::from_millis(10) * (read / (64 * 1024)) as u32;
            if let Some(wait) = due.checked_duration_since(Instant::now()) {
                std::thread::sleep(wait);
            }
            let before = probe();
            if before.downloaded <= read as u64 && !before.done {
                stalls += 1;
            }
            read += reader.read(&mut buf).unwrap();
        }
        drop(reader);
        let _ = std::fs::remove_dir_all(dir);
        stalls
    }

    #[test]
    fn slower_than_real_time_source_skips_without_the_gate_and_not_with_it() {
        assert!(play(false) > 0, "ungated playback must underrun");
        assert_eq!(play(true), 0, "gated playback must not underrun");
    }
}
