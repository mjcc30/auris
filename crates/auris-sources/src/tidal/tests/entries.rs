//! Mapping of the Tidal JSON into browse entries.

use super::super::entries::*;
use super::super::json::get_u64;
use super::*;

#[test]
fn parse_album_items_wrapper() {
    // /albums/{id}/items wraps each track in {"item": {...}}
    let body = json!({"items": [
        {"type": "track", "item": {"id": 101, "title": "So What", "trackNumber": 1,
            "duration": 545.0, "artist": {"name": "Miles Davis"}, "audioQuality": "LOSSLESS"}},
        {"id": 102, "title": "Direct", "trackNumber": 2, "duration": 10.0, "audioQuality": "HI_RES"}
    ]});
    let tracks: Vec<_> = items_of(&body, "items")
        .iter()
        .filter_map(|t| track_entry("t1", t))
        .collect();
    assert_eq!(tracks.len(), 2);
    assert!(tracks[0].uri.ends_with("/track/101"));
    assert!(tracks[0].name.contains("Miles Davis"));
    assert!(tracks[0].name.contains("09:05"));
    match tracks[1].format.unwrap() {
        AudioFormat::Pcm {
            sample_rate, bits, ..
        } => assert_eq!((sample_rate, bits), (192000, 24)),
        _ => panic!(),
    }
}

#[test]
fn section_page_mapping() {
    // v1 page names confirmed against third-party clients (music_assistant, hifi-api) — #290
    assert_eq!(section_page("explore").unwrap().0, "explore");
    assert_eq!(section_page("new").unwrap().0, "explore_new_music");
    assert_eq!(section_page("top").unwrap().0, "explore_top_music");
    assert_eq!(
        section_page("videos").unwrap().0,
        "mymusic_recommended_videos"
    );
    assert_eq!(section_page("hires").unwrap().0, "hi_res");
    // #514 — under the "explorer" dir, plus the web-only pages videos/mix
    assert_eq!(section_page("explorer/explore").unwrap().0, "explore");
    assert_eq!(section_page("explorer/top").unwrap().0, "explore_top_music");
    assert_eq!(section_page("explorer/allvideos").unwrap().0, "videos");
    assert_eq!(section_page("explorer/mixpage").unwrap().0, "mix");
    assert!(section_page("favorites").is_none());
    assert!(section_page("nimportequoi").is_none());
}

#[test]
fn page_modules_and_items_parsing() {
    let body = page_fixture();
    let modules = page_modules(&body);
    assert_eq!(modules.len(), 4);
    let n: usize = modules.iter().map(|m| module_items(m).len()).sum();
    assert_eq!(n, 6, "2 tracks + 1 album + 2 highlights + 1 video");
    // pagedList items are unwrapped from {type, item}
    let first_track = module_items(modules[0])[0];
    assert_eq!(get_u64(first_track, "id"), Some(501));
    // named-array module (videos)
    let videos = module_items(modules[3]);
    assert_eq!(videos.len(), 1);
    assert_eq!(get_u64(videos[0], "id"), Some(801));
}

#[test]
fn item_entry_classification() {
    let body = page_fixture();
    let modules = page_modules(&body);
    let entries: Vec<BrowseEntry> = modules
        .iter()
        .flat_map(|m| module_items(m))
        .filter_map(|it| item_entry("t1", it))
        .collect();
    let uris: Vec<&str> = entries.iter().map(|e| e.uri.as_str()).collect();
    assert!(uris.contains(&"src://t1/track/501"), "{uris:?}");
    assert!(uris.contains(&"src://t1/track/502"), "{uris:?}");
    assert!(uris.contains(&"src://t1/album/601"), "{uris:?}");
    assert!(uris.contains(&"src://t1/artist/701"), "{uris:?}");
    assert!(uris.contains(&"src://t1/playlist/uuid-1"), "{uris:?}");
    // video listed but not playable (audio-only player)
    let vid = entries
        .iter()
        .find(|e| e.uri == "src://t1/video/801")
        .unwrap();
    assert!(!vid.is_audio && !vid.is_dir);
    assert!(vid.name.contains("Clip A"));
    // piste HI_RES_LOSSLESS -> format 24/192
    let t502 = entries
        .iter()
        .find(|e| e.uri == "src://t1/track/502")
        .unwrap();
    match t502.format.unwrap() {
        AudioFormat::Pcm {
            sample_rate, bits, ..
        } => assert_eq!((sample_rate, bits), (192000, 24)),
        _ => panic!(),
    }
}

#[test]
fn item_entry_heuristics_without_type() {
    // items without a `type` field: heuristics on the present fields
    assert!(
        item_entry("t1", &json!({"id": 1, "uuid": "u", "title": "P"}))
            .unwrap()
            .uri
            .contains("playlist/")
    );
    assert!(
        item_entry(
            "t1",
            &json!({"id": 2, "title": "T", "duration": 10.0, "trackNumber": 1})
        )
        .unwrap()
        .uri
        .contains("track/")
    );
    assert!(
        item_entry("t1", &json!({"id": 3, "title": "A", "numberOfTracks": 5}))
            .unwrap()
            .uri
            .contains("album/")
    );
    assert!(
        item_entry("t1", &json!({"id": 4, "name": "Art"}))
            .unwrap()
            .uri
            .contains("artist/")
    );
    assert!(item_entry("t1", &json!({"foo": "bar"})).is_none());
}

#[test]
fn home_feed_entries_v2_and_v1() {
    let v2: Value = serde_json::from_str(HOME_FEED_V2).unwrap();
    let es = home_feed_entries("t1", &v2);
    assert!(
        es.iter()
            .any(|e| e.uri == "src://t1/track/501" && e.is_audio)
    );
    assert!(es.iter().any(|e| e.uri == "src://t1/album/601" && e.is_dir));
    assert!(es.iter().any(|e| e.uri == "src://t1/playlist/uuid-1"));
    // v1 pages shape (rows[].modules[]) is accepted too (fallback path)
    let v1 = page_fixture();
    let es1 = home_feed_entries("t1", &v1);
    assert!(es1.iter().any(|e| e.uri == "src://t1/track/501"));
}

#[test]
fn activity_entries_parsing() {
    let body: Value = serde_json::from_str(ACTIVITIES).unwrap();
    let es = activity_entries("t1", &body);
    assert!(
        es.iter()
            .any(|e| e.uri == "src://t1/album/161451880" && e.is_dir)
    );
    assert!(
        es.iter()
            .any(|e| e.uri == "src://t1/track/999" && e.is_audio)
    );
}

#[test]
fn folder_and_mix_entries_parsing() {
    let folders: Value = serde_json::from_str(FOLDERS).unwrap();
    let es = folder_entries("t1", "collection/playlists", &folders);
    assert!(
        es.iter()
            .any(|e| e.uri == "src://t1/playlist/uuid-9" && e.name == "Playlist publique")
    );
    assert!(
        es.iter()
            .any(|e| e.uri == "src://t1/collection/playlists/folder/f9" && e.is_dir)
    );
    let mixes: Value = serde_json::from_str(MIXES).unwrap();
    let ms = mix_entries("t1", &mixes);
    assert!(
        ms.iter()
            .any(|e| e.uri == "src://t1/mix/mx1" && !e.is_audio)
    );
}
