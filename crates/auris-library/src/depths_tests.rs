//! What the second reading of the ALAC depths (#1089) reads, and when.

use std::path::{Path, PathBuf};

use auris_core::{Source, SourceKind};
use auris_sources::make_uri;

use super::*;
use crate::Library;

fn pcm(bits: u8, codec: Option<Codec>) -> AudioFormat {
    AudioFormat::Pcm {
        sample_rate: 96_000,
        bits,
        channels: 1,
        codec,
    }
}

fn track(source: &str, file: &str, format: AudioFormat) -> Track {
    let mut t = Track::new(make_uri(source, file), source.into());
    t.id = file.into();
    t.format = Some(format);
    t
}

#[test]
fn only_alac_tracks_without_their_depth_are_listed_1089() {
    let listed = |file, format| may_be_wrong(&track("s", file, format));
    assert!(listed("a.m4a", pcm(16, Some(Codec::Alac))));
    assert!(listed("a.caf", pcm(0, Some(Codec::Alac))));
    assert!(listed("A.M4A", pcm(16, None)));
    assert!(!listed("a.m4a", pcm(24, Some(Codec::Alac))));
    assert!(!listed("a.m4a", pcm(16, Some(Codec::Aac))));
    assert!(!listed("a.flac", pcm(16, Some(Codec::Flac))));
    assert!(!listed("a.wv", pcm(16, None)));
}

/// A library on a music folder of its own, removed at the end.
struct Music {
    root: PathBuf,
    source: String,
    sources: Arc<SourcesManager>,
    lib: Library,
}

impl Drop for Music {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Music {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("auris-depths-{}", uuid::Uuid::new_v4()));
        let folder = root.join("music");
        std::fs::create_dir_all(&folder).unwrap();
        let source = Source::new_local("music", folder.to_str().unwrap());
        let id = source.id.clone();
        let sources = Arc::new(SourcesManager::new(vec![source]).unwrap());
        let lib = Library::open(&root.join("data"), sources.clone()).unwrap();
        Music {
            root,
            source: id,
            sources,
            lib,
        }
    }

    fn add_file(&self) {
        let fixture =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../auris-player/tests/fixtures/alac24.m4a");
        std::fs::copy(fixture, self.root.join("music/a.m4a")).unwrap();
    }

    /// Stores a 16-bit ALAC track, as an older Auris did.
    fn add_track(&self, source: &str) {
        let t = track(source, "a.m4a", pcm(16, Some(Codec::Alac)));
        self.lib.upsert_track(&t).unwrap();
    }

    /// Forgets the list made at the start, as before the first one.
    fn forget_list(&self) {
        let unread = self.lib.covers.db.open_tree(TREE_UNREAD).unwrap();
        unread.remove(LISTED).unwrap();
    }

    /// One start: how many tracks are left to read, then how many changed.
    fn start(&self) -> (usize, usize) {
        let left = list(&self.lib.covers).unwrap();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let covers = Arc::downgrade(&self.lib.covers);
        (left, rt.block_on(read(&covers, &self.sources)).unwrap())
    }

    fn bits(&self) -> u8 {
        match self.lib.track("a.m4a").unwrap().format {
            Some(AudioFormat::Pcm { bits, .. }) => bits,
            other => panic!("{other:?}"),
        }
    }
}

#[test]
fn a_file_out_of_reach_is_read_at_a_later_start_1089() {
    let music = Music::new();
    music.add_track(&music.source);
    music.forget_list();
    assert_eq!(music.start(), (1, 0));
    assert_eq!(music.bits(), 16);
    music.add_file();
    assert_eq!(music.start(), (1, 1));
    assert_eq!(music.bits(), 24);
    assert_eq!(music.start(), (0, 0));
}

#[test]
fn the_list_is_made_once_1089() {
    let music = Music::new();
    music.add_file();
    // stored after the first start: a later one does not look for it
    music.add_track(&music.source);
    assert_eq!(music.start(), (0, 0));
    assert_eq!(music.bits(), 16);
}

#[test]
fn a_track_of_a_stream_is_never_opened_1089() {
    let music = Music::new();
    let mut deezer = Source::new_local("deezer", "");
    deezer.id = "deezer".into();
    deezer.kind = SourceKind::Deezer;
    music.sources.add(deezer).unwrap();
    music.add_track("deezer");
    music.forget_list();
    assert_eq!(music.start(), (1, 0));
    assert_eq!(music.start(), (0, 0));
}
