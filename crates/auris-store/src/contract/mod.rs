//! What every adapter must do, whatever its database: `suite`, then `kills`,
//! `damages`, `damaged_track` and `full`, which need to know a little more. Each case has a folder
//! of its own and opens it once.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use auris_core::{Album, Artist, Track};
use serde::Serialize;

use crate::{Result, Store};

mod changes;
mod damage;
mod full;
mod index;
mod kept;
mod kills;
mod regroup;
mod user;
mod wait;

pub(crate) use damage::damages;
pub(crate) use full::full;
pub(crate) use index::damaged_track;
pub(crate) use kills::kills;
pub(crate) use user::sample;
pub(crate) use wait::wait;

pub(crate) type Open<'a> = &'a dyn Fn(&Path) -> Result<Box<dyn Store>>;

type Case = (&'static str, fn(&dyn Store));

pub(crate) fn suite(open: Open) {
    let cases: [Case; 18] = [
        ("tracks", index::tracks),
        ("albums and artists", index::albums_and_artists),
        ("kept about a track", index::kept_about_a_track),
        ("everything kept", kept::each_kept),
        ("an id without its record", kept::ids_of_lost_tracks),
        ("marks of a restore", index::marks_of_a_restore),
        ("room", full::room),
        ("favorites and pins", user::favorites_and_pins),
        ("history and skips", user::history_and_skips),
        ("records of the user", user::records),
        ("all the user data", user::replaced),
        ("named records", user::named_records),
        ("factory reset", kept::reset),
        ("a dropped change", changes::dropped),
        ("one handle per thread", changes::one_handle_per_thread),
        ("no half change", changes::no_half_change),
        ("a batch of a scan", regroup::scan_batch),
        ("regroup", regroup::in_one_change),
    ];
    for (name, case) in cases {
        println!("contract: {name}");
        let folder = Folder::new();
        case(&*open(&folder.0).unwrap());
    }
}

/// Removed at the end, unless the test failed.
pub(crate) struct Folder(pub(crate) PathBuf);

impl Folder {
    /// In `AURIS_STORE_DIR`, or the temporary folder: a real disk is what is
    /// measured, and `/tmp` is often memory.
    pub(crate) fn new() -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let base = std::env::var_os("AURIS_STORE_DIR").map(PathBuf::from);
        let name = format!(
            "auris-store-{}-{}",
            std::process::id(),
            COUNT.fetch_add(1, Ordering::Relaxed)
        );
        let folder = base.unwrap_or_else(std::env::temp_dir).join(name);
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        Folder(folder)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

/// The same random numbers for the same seed.
pub(crate) struct Rng(pub(crate) u64);

impl Rng {
    pub(crate) fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let z = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub(crate) fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }
}

/// A number of the environment, for the long runs.
pub(crate) fn setting(name: &str, default: u64) -> u64 {
    let value = std::env::var(name).ok();
    value.map_or(default, |v| v.parse().expect("a number"))
}

fn json(v: &impl Serialize) -> serde_json::Value {
    serde_json::to_value(v).unwrap()
}

/// The models have no `==`.
#[track_caller]
pub(crate) fn same(a: &impl Serialize, b: &impl Serialize) {
    assert_eq!(json(a), json(b));
}

pub(crate) fn track(id: &str, uri: &str, artist: &str, album: &str) -> Track {
    let mut t = Track::new(uri.into(), "music".into());
    t.id = id.into();
    // not the time of the test: two equal tracks stay equal
    t.added_at = 1;
    t.album = album.into();
    t.artist = artist.into();
    t.album_artist = artist.into();
    t.duration_secs = Some(226.96);
    t.finalize_keys();
    t
}

pub(crate) fn album(id: &str, artist: &str, title: &str) -> Album {
    Album {
        id: id.into(),
        title: title.into(),
        artist: artist.into(),
        year: None,
        cover_track_id: None,
        track_count: 0,
        duration_secs: 0.0,
        label: None,
        publisher: None,
        copyright: None,
    }
}

pub(crate) fn artist(id: &str, name: &str) -> Artist {
    Artist {
        id: id.into(),
        name: name.into(),
        album_count: 0,
        cover_track_id: None,
    }
}
