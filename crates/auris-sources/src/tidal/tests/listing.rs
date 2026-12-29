//! Browse paths against a mock server.

use super::super::listing::V2_HOME_FEED_PATH;
use super::*;

#[test]
fn root_listing_dirs() {
    // #514 — root mirrors the tidal.com web nav: Accueil / Explorer / Ma collection.
    let entries = list_sync(&client(), "t1", "").unwrap();
    let rels: Vec<&str> = entries.iter().map(|e| e.uri.as_str()).collect();
    for want in ["home", "explorer", "collection"] {
        assert!(
            rels.iter().any(|u| u == &format!("src://t1/{want}")),
            "section manquante: {want} dans {rels:?}"
        );
    }
    assert!(entries.iter().all(|e| e.is_dir));
}

#[test]
fn unknown_path_err() {
    assert!(list_sync(&client(), "t1", "nimportequoi").is_err());
}

#[test]
fn list_sync_web_nav_parity() {
    let c = mock_tidal(&[
        ("/v1/sessions", 200, ME),
        (V2_HOME_FEED_PATH, 200, HOME_FEED_V2),
        ("/v2/feed/activities", 200, ACTIVITIES),
        ("/v2/favorites/mixes", 200, MIXES),
        ("/v2/my-collection/playlists/folders", 200, FOLDERS),
        ("/v1/pages/explore_top_music", 200, PAGE_TOP),
        (
            "/v1/users/42/favorites/videos",
            200,
            r#"{"items":[{"id":801,"title":"Clip A","duration":210}]}"#,
        ),
        (
            "/v1/users/42/favorites/tracks",
            200,
            r#"{"items":[{"id":501,"title":"Song A","trackNumber":1,"duration":200.0,"artist":{"name":"ArtA"},"audioQuality":"LOSSLESS"}]}"#,
        ),
        (
            "/v1/users/42/playlists",
            200,
            r#"{"items":[{"uuid":"uuid-1","title":"Mix du vendredi"}]}"#,
        ),
    ]);
    // root = web nav
    let root = list_sync(&c, "t1", "").unwrap();
    let names: Vec<&str> = root.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["Accueil", "Explorer", "Ma collection"]);
    // home: activity dir + flattened v2 feed
    let home = list_sync(&c, "t1", "home").unwrap();
    assert!(
        home.iter()
            .any(|e| e.uri == "src://t1/home/activity" && e.is_dir)
    );
    assert!(
        home.iter()
            .any(|e| e.uri == "src://t1/track/501" && e.is_audio)
    );
    assert!(home.iter().any(|e| e.uri == "src://t1/album/601"));
    assert!(home.iter().any(|e| e.uri == "src://t1/playlist/uuid-1"));
    // social activity feed
    let act = list_sync(&c, "t1", "home/activity").unwrap();
    assert!(act.iter().any(|e| e.uri == "src://t1/album/161451880"));
    assert!(act.iter().any(|e| e.uri == "src://t1/track/999"));
    // explorer subdirs + a page, and the legacy root alias still resolves
    let ex = list_sync(&c, "t1", "explorer").unwrap();
    assert!(ex.iter().any(|e| e.uri == "src://t1/explorer/top"));
    assert!(ex.iter().any(|e| e.uri == "src://t1/explorer/allvideos"));
    let top = list_sync(&c, "t1", "explorer/top").unwrap();
    assert!(top.iter().any(|e| e.uri == "src://t1/track/501"));
    let top_legacy = list_sync(&c, "t1", "top").unwrap();
    assert_eq!(top.len(), top_legacy.len());
    // collection
    let col = list_sync(&c, "t1", "collection").unwrap();
    for k in [
        "albums",
        "artists",
        "tracks",
        "videos",
        "mixes",
        "playlists",
    ] {
        assert!(
            col.iter()
                .any(|e| e.uri == format!("src://t1/collection/{k}")),
            "{k}"
        );
    }
    let vids = list_sync(&c, "t1", "collection/videos").unwrap();
    assert!(
        vids.iter()
            .any(|e| e.uri == "src://t1/video/801" && !e.is_audio)
    );
    let mixes = list_sync(&c, "t1", "collection/mixes").unwrap();
    assert!(
        mixes
            .iter()
            .any(|e| e.uri == "src://t1/mix/mx1" && !e.is_audio)
    );
    let pls = list_sync(&c, "t1", "collection/playlists").unwrap();
    assert!(pls.iter().any(|e| e.uri == "src://t1/playlist/uuid-9"));
    assert!(
        pls.iter()
            .any(|e| e.uri == "src://t1/collection/playlists/folder/f9")
    );
    let sub = list_sync(&c, "t1", "collection/playlists/folder/f9").unwrap();
    assert!(sub.iter().any(|e| e.uri == "src://t1/playlist/uuid-9"));
    // legacy favorites / playlists paths still resolve
    let fav = list_sync(&c, "t1", "favorites/tracks").unwrap();
    assert!(fav.iter().any(|e| e.uri == "src://t1/track/501"));
    let own = list_sync(&c, "t1", "playlists").unwrap();
    assert!(own.iter().any(|e| e.uri == "src://t1/playlist/uuid-1"));
}

#[test]
fn home_feed_falls_back_to_v1_pages_home() {
    let c = mock_tidal(&[("/v1/sessions", 200, ME), ("/v1/pages/home", 200, PAGE_TOP)]);
    // no /v2 route -> 404 -> fallback to the v1 pages/home answer
    let home = list_sync(&c, "t1", "home").unwrap();
    assert!(home.iter().any(|e| e.uri == "src://t1/track/501"));
}

#[test]
fn playlists_fall_back_to_v1_on_v2_error() {
    let c = mock_tidal(&[
        ("/v1/sessions", 200, ME),
        (
            "/v2/my-collection/playlists/folders",
            500,
            r#"{"error":"boom"}"#,
        ),
        (
            "/v1/users/42/playlists",
            200,
            r#"{"items":[{"uuid":"uuid-1","title":"Own"}]}"#,
        ),
        (
            "/v1/users/42/favorites/playlists",
            200,
            r#"{"items":[{"uuid":"uuid-2","title":"Fav"}]}"#,
        ),
    ]);
    let pls = list_sync(&c, "t1", "collection/playlists").unwrap();
    assert!(pls.iter().any(|e| e.uri == "src://t1/playlist/uuid-1"));
    assert!(pls.iter().any(|e| e.uri == "src://t1/playlist/uuid-2"));
}
