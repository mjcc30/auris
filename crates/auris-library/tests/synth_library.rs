//! Tests of the bench generator (benches/synth.rs).
#[path = "../benches/synth.rs"]
mod synth;

use std::collections::HashSet;
use synth::synth_tracks;

#[test]
fn deterministic_and_sized() {
    let a = synth_tracks(500, 7);
    let b = synth_tracks(500, 7);
    assert_eq!(a.len(), 500);
    assert!(
        a.iter()
            .zip(&b)
            .all(|(x, y)| x.id == y.id && x.title == y.title && x.uri == y.uri)
    );
    assert_ne!(a[3].title, synth_tracks(500, 8)[3].title);
}

#[test]
fn ids_and_uris_unique_keys_filled() {
    let t = synth_tracks(2000, 1);
    assert_eq!(t.iter().map(|x| &x.id).collect::<HashSet<_>>().len(), 2000);
    assert_eq!(t.iter().map(|x| &x.uri).collect::<HashSet<_>>().len(), 2000);
    assert!(
        t.iter()
            .all(|x| !x.album_key.is_empty() && !x.artist_key.is_empty())
    );
    assert!(t.iter().map(|x| &x.album_key).collect::<HashSet<_>>().len() > 100);
}
