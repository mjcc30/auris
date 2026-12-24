//! A genre card and the view it opens count the same tracks (#1017).

#[allow(dead_code)] // nothing to scan here
mod common;

use std::collections::HashSet;

use auris_core::Track;
use auris_library::Library;

fn add(lib: &Library, n: usize, album: &str, genre: &str) {
    let mut t = Track::new(format!("src://s/{n}.mp3"), "s".into());
    t.album_artist = "Alpha".into();
    t.album = album.into();
    t.genre = Some(genre.into());
    t.finalize_keys();
    lib.upsert_track(&t).unwrap();
}

#[test]
fn a_genre_view_holds_the_tracks_its_card_counts() {
    let root = common::tmp("genres");
    std::fs::create_dir_all(root.join("music")).unwrap();
    let lib = common::open(&root);
    for (n, (album, genre)) in [
        ("One", "Électro"),
        ("One", "Électro"),
        ("Two", "électro"),
        ("Three", "Rock; ÉLECTRO"),
        // no accent: a card of its own
        ("Four", "Electro"),
        ("Five", "rock ;Jazz;"),
        ("Six", "ROCK"),
    ]
    .into_iter()
    .enumerate()
    {
        add(&lib, n, album, genre);
    }

    let mut cards: Vec<(String, usize, usize)> = lib
        .genres()
        .into_iter()
        .map(|card| {
            // any spelling of the card opens the same tracks
            for name in [
                card.name.clone(),
                card.name.to_lowercase(),
                card.name.to_uppercase(),
            ] {
                let view = lib.tracks_filtered(Some(&name), None);
                let albums: HashSet<&str> = view.iter().map(|t| t.album_key.as_str()).collect();
                assert_eq!(
                    (view.len(), albums.len()),
                    (card.track_count, card.album_count),
                    "{name}"
                );
                let (total, _) = lib.tracks_page(Some(&name), None, None, 100, 0);
                assert_eq!(total, card.track_count, "{name}");
            }
            (card.name.to_lowercase(), card.track_count, card.album_count)
        })
        .collect();
    cards.sort();
    let want = [
        ("electro", 1, 1),
        ("jazz", 1, 1),
        ("rock", 3, 3),
        ("électro", 4, 3),
    ]
    .map(|(name, tracks, albums)| (name.to_string(), tracks, albums));
    assert_eq!(cards, want);

    drop(lib);
    let _ = std::fs::remove_dir_all(&root);
}
