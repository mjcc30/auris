//! How long a reader, and a person who adds a favorite, wait while a scan writes.
//! A measure, not a test: run it on the machine in question.

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use auris_core::FavKind;

use super::{Folder, Rng, album, artist, setting, track};
use crate::Store;

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1e3
}

/// The times of a kind of action.
struct Times(Vec<f64>);

impl Times {
    fn at(&mut self, share: f64) -> f64 {
        self.0.sort_by(f64::total_cmp);
        let last = self.0.len().saturating_sub(1);
        let i = (self.0.len() as f64 * share) as usize;
        self.0.get(i.min(last)).copied().unwrap_or(0.0)
    }
}

/// Repeats `action` every `pause` until `stop`.
fn repeat(stop: &AtomicBool, pause: Duration, mut action: impl FnMut()) -> Times {
    let mut times = Vec::new();
    while !stop.load(Ordering::Relaxed) {
        let t = Instant::now();
        action();
        times.push(ms(t));
        std::thread::sleep(pause);
    }
    Times(times)
}

/// Every track of the library in the order of the folders; `round` changes them.
fn scan(store: &dyn Store, tracks: usize, batch: usize, round: u64) -> Times {
    let mut times = Vec::new();
    for from in (0..tracks).step_by(batch) {
        let files: Vec<_> = (from..tracks.min(from + batch))
            .map(|n| {
                let by = format!("Artist {}", n / 90);
                // random ids, as those of a real library
                let id = format!("{:016x}-of-a-track", Rng(n as u64).next());
                let uri = format!("src://music/{by}/Album {}/{n:06}.flac", n / 13);
                let mut t = track(&id, &uri, &by, &format!("Album {}", n / 13));
                t.modified_at = Some(round.cast_signed());
                t.lyrics = (n % 8 == 0).then(|| format!("{n} la la ").repeat(120));
                (n, t)
            })
            .collect();
        let t = Instant::now();
        let mut c = store.change().unwrap();
        for (n, mut t) in files {
            if let Some(old) = c.track_by_uri(&t.uri).unwrap() {
                t.id = old.id;
            } else if n % 13 == 0 {
                let id = format!("{:016x}-of-an-album", Rng(n as u64).next());
                c.put_album(&t.album_key, &album(&id, &t.artist, &t.album))
                    .unwrap();
                let id = format!("{:016x}-of-an-artist", Rng(n as u64 / 90).next());
                c.put_artist(&t.artist_key, &artist(&id, &t.artist))
                    .unwrap();
            }
            c.put_track(&t).unwrap();
        }
        c.commit().unwrap();
        times.push(ms(t));
    }
    Times(times)
}

/// `cases`: pages of the WAL before a checkpoint, and tracks in a batch; 0 tracks
/// for no scan at all. `open` takes the folder and the pages.
pub(crate) fn wait(open: &dyn Fn(&Path, u32) -> Box<dyn Store>, wal: &str, cases: &[(u32, usize)]) {
    let tracks = setting("AURIS_STORE_TRACKS", 16_000) as usize;
    println!("{tracks} tracks, 3 rescans that change every track, times in ms");
    println!(
        "| pages, batch | read p50 | read p99 | read worst | favorite p50 | favorite p99 | \
         favorite worst | list worst | commit p50 | commit worst | scan s | WAL MB | opening |"
    );
    println!("|---|---|---|---|---|---|---|---|---|---|---|---|---|");
    for &(pages, batch) in cases {
        let folder = Folder::new();
        // closed, so that the first case does not pay for the filling
        let store = open(&folder.0, pages);
        scan(&*store, tracks, 1000, 0);
        drop(store);
        let t = Instant::now();
        let store = open(&folder.0, pages);
        let opening = ms(t);
        let (stop, largest) = (AtomicBool::new(false), AtomicU64::new(0));
        let (store, stop) = (&*store, &stop);
        std::thread::scope(|s| {
            let reads = s.spawn(move || {
                let mut r = Rng(11);
                repeat(stop, Duration::from_micros(500), || {
                    let n = r.below(tracks as u64);
                    let id = format!("{:016x}-of-a-track", Rng(n).next());
                    assert!(store.view().unwrap().track(&id).unwrap().is_some());
                })
            });
            let lists = s.spawn(move || {
                repeat(stop, Duration::from_secs(2), || {
                    let v = store.long_view().unwrap();
                    v.each_track(&mut |t| drop(std::hint::black_box(t)))
                        .unwrap();
                })
            });
            let favorites = s.spawn(move || {
                let mut on = false;
                repeat(stop, Duration::from_millis(100), || {
                    on = !on;
                    let mut c = store.change().unwrap();
                    c.set_favorite(FavKind::Track, "a track", on).unwrap();
                    c.commit().unwrap();
                })
            });
            let file = folder.0.join(wal);
            let largest = &largest;
            s.spawn(move || {
                repeat(stop, Duration::from_millis(50), || {
                    let size = std::fs::metadata(&file).map_or(0, |m| m.len());
                    largest.fetch_max(size, Ordering::Relaxed);
                })
            });
            let t = Instant::now();
            let mut commits = Times(Vec::new());
            match batch {
                0 => std::thread::sleep(Duration::from_secs(6)),
                _ => {
                    for round in 1..=3 {
                        commits.0.extend(scan(store, tracks, batch, round).0);
                    }
                }
            }
            let took = t.elapsed().as_secs_f64() / 3.0;
            stop.store(true, Ordering::Relaxed);
            let [mut reads, mut lists, mut favorites] =
                [reads, lists, favorites].map(|h| h.join().unwrap());
            println!(
                "| {pages}, {batch} | {:.1} | {:.1} | {:.0} | {:.1} | {:.0} | {:.0} | {:.0} | \
                 {:.0} | {:.0} | {took:.1} | {:.1} | {opening:.0} |",
                reads.at(0.5),
                reads.at(0.99),
                reads.at(1.0),
                favorites.at(0.5),
                favorites.at(0.99),
                favorites.at(1.0),
                lists.at(1.0),
                commits.at(0.5),
                commits.at(1.0),
                largest.load(Ordering::Relaxed) as f64 / 1e6,
            );
        });
    }
}
