use auris_core::{Source, SourceKind};
use serde_json::json;

use super::api::*;
use super::entries::*;
use super::listing::*;
use super::*;

#[test]
fn track_entry_nom_artiste_titre() {
    let t = json!({"id": "1871631", "name": "Sunrise", "artist_name": "Some Artist"});
    let e = track_entry("jm", &t).unwrap();
    assert!(e.is_audio);
    assert_eq!(e.name, "Some Artist — Sunrise");
    assert_eq!(e.uri, "src://jm/track/1871631");
}

#[test]
fn track_entry_sans_id_rejetee() {
    assert!(track_entry("jm", &json!({"name": "x"})).is_none());
}

#[test]
fn results_of_results() {
    let body = json!({"headers": {}, "results": [{"id": "1"}, {"id": "2"}]});
    assert_eq!(results_of(&body).len(), 2);
    assert!(results_of(&json!({"error": "bad client_id"})).is_empty());
}

#[test]
fn source_sans_client_id_message_clair() {
    let src = Source {
        id: "jm".into(),
        name: "Jamendo".into(),
        kind: SourceKind::Jamendo { client_id: None },
        enabled: true,
    };
    let s = JamendoSource::new(src).unwrap();
    let err = s.client_id().unwrap_err().to_string();
    assert!(err.contains("client_id manquant"), "{err}");
    assert!(err.contains("developer.jamendo.com"), "{err}");
}

#[test]
fn source_kind_serde() {
    let src: Source = serde_json::from_str(
        r#"{"id":"j","name":"Jamendo","enabled":true,"kind":"jamendo","client_id":"abc123"}"#,
    )
    .unwrap();
    assert!(matches!(
        src.kind,
        SourceKind::Jamendo {
            client_id: Some(ref id)
        } if id == "abc123"
    ));
    // without client_id -> None (backward compatible)
    let src2: Source =
        serde_json::from_str(r#"{"id":"j","name":"Jamendo","enabled":true,"kind":"jamendo"}"#)
            .unwrap();
    assert!(matches!(src2.kind, SourceKind::Jamendo { client_id: None }));
    let s = serde_json::to_string(&src).unwrap();
    assert!(s.contains(r#""kind":"jamendo""#), "{s}");
}

#[test]
fn chemin_inconnu() {
    assert!(list_sync("jm", "cid", "nimportequoi").is_err());
}

// --- #156: API v3.0 pitfalls observed with curl ---

#[test]
fn racine_sans_order() {
    // any `order=` returns 0 results with our client_id
    let u = root_url();
    assert!(u.contains("/tracks/"), "{u}");
    assert!(!u.contains("order="), "{u}");
    assert!(u.contains("limit=50"), "{u}");
}

#[test]
fn ouverture_avec_id_pas_trackid() {
    // #318 (curl 2026-12): `trackid=` is no longer recognized on
    // /tracks/ (API warning, result = default track 168); `id=` returns
    // exactly the requested track with its `audio` field.
    let u = open_url("168");
    assert!(u.contains("id=168"), "{u}");
    assert!(!u.contains("trackid="), "{u}");
}

#[test]
fn api_error_rien_sur_succes() {
    let ok = json!({"headers": {"status": "success", "code": 0}, "results": []});
    assert!(api_error(&ok).is_none());
    // top-level `error` (legacy shape)
    let legacy = json!({"error": "bad client_id", "results": []});
    assert_eq!(api_error(&legacy).as_deref(), Some("bad client_id"));
}

#[test]
fn api_error_entete_failed() {
    // suspended application: the message is in headers.error_message,
    // NOT in a top-level `error` field — must not pass silently (#318)
    let body = json!({
        "headers": {"status": "failed", "code": 11,
                    "error_message": "Suspended Application Error"},
        "results": []
    });
    let e = api_error(&body).expect("must be an error");
    assert!(e.contains("Suspended Application Error"), "{e}");
    // no headers at all -> no error (not an API failure envelope)
    assert!(api_error(&json!({"results": []})).is_none());
    // failed without message
    let body2 = json!({"headers": {"status": "failed"}, "results": []});
    assert!(api_error(&body2).unwrap().contains("status != success"));
}

#[test]
fn audio_of_trouve_la_bonne_piste() {
    let body = json!({"headers": {"status": "success"}, "results": [
        {"id": "1", "audio": "https://cdn/1.mp3"},
        {"id": "1848357", "audio": "https://cdn/1848357.mp3"}
    ]});
    assert_eq!(
        audio_of(&body, "1848357").as_deref(),
        Some("https://cdn/1848357.mp3")
    );
    // unknown id -> 1st result fallback
    assert_eq!(audio_of(&body, "999").as_deref(), Some("https://cdn/1.mp3"));
    // empty results / missing audio -> None
    assert!(audio_of(&json!({"results": []}), "1").is_none());
    assert!(audio_of(&json!({"results": [{"id": "1"}]}), "1").is_none());
    assert!(audio_of(&json!({"results": [{"id": "1", "audio": "  "}]}), "1").is_none());
}

#[test]
fn audio_cache_key_stable() {
    assert_eq!(audio_cache_key("1848357"), "audio-1848357");
}

#[test]
fn recherche_via_artists_albums_namesearch() {
    // `search=`/`namesearch=` on /tracks/ return 0 results
    let urls = search_index_urls("rock");
    assert_eq!(urls.len(), 2);
    assert!(
        urls[0].contains("/artists/") && urls[0].contains("namesearch=rock"),
        "{}",
        urls[0]
    );
    assert!(
        urls[1].contains("/albums/") && urls[1].contains("namesearch=rock"),
        "{}",
        urls[1]
    );
    assert!(
        artist_tracks_url("152").contains("/artists/tracks/")
            && artist_tracks_url("152").contains("id=152")
    );
    assert!(
        album_tracks_url("96").contains("/albums/tracks/")
            && album_tracks_url("96").contains("id=96")
    );
}

#[test]
fn embedded_tracks_extrait_le_champ_tracks() {
    let body = json!({
        "headers": {"status": "success"},
        "results": [{"id": "152", "name": "Fish Bone Rocket", "tracks": [
            {"id": "44639", "name": "Ta Liberté", "audio": "https://…/trackid=44639"},
            {"id": "44640", "name": "Shazaam", "audio": "https://…/trackid=44640"}
        ]}]
    });
    let t = embedded_tracks(&body);
    assert_eq!(t.len(), 2);
    assert_eq!(get_str(&t[0], "id"), Some("44639"));
    // response without tracks field -> nothing
    assert!(embedded_tracks(&json!({"results": [{"id": "1"}]})).is_empty());
    assert!(embedded_tracks(&json!({})).is_empty());
}

// --- explore browsing (#249) ---

#[test]
fn racine_explore_dossiers() {
    // the root lists explore dirs, not tracks; list_sync("") would hit
    // the network, so check the dir builders directly
    let rel = "";
    let d = dir_entry("jm", "albums", "Albums");
    assert!(d.is_dir);
    assert_eq!(d.uri, "src://jm/albums");
    let a = album_dir("jm", &json!({"id": "96", "name": "A", "artist_name": "B"})).unwrap();
    assert_eq!(a.uri, "src://jm/album/96");
    assert_eq!(a.name, "B — A");
    assert!(a.is_dir);
    assert_eq!(
        artist_dir("jm", &json!({"id": "152", "name": "X"}))
            .unwrap()
            .uri,
        "src://jm/artist/152"
    );
    assert_eq!(
        genre_dir("jm", &json!({"name": "rock"})).unwrap().uri,
        "src://jm/genre/rock"
    );
    assert_eq!(
        playlist_dir("jm", &json!({"id": "7", "name": "P", "user_name": "u"}))
            .unwrap()
            .name,
        "u — P"
    );
    let _ = rel;
}

#[test]
fn urls_explore() {
    assert!(albums_url().contains("/albums/?") && albums_url().contains("limit=50"));
    assert!(artists_url().contains("/artists/?"));
    assert!(genres_url().contains("/tags/?"));
    assert!(playlists_url().contains("/playlists/?"));
    assert!(
        genre_tracks_url("hip hop").contains("tags=hip%20hop"),
        "{}",
        genre_tracks_url("hip hop")
    );
    assert!(
        playlist_tracks_url("7").contains("/playlists/tracks/")
            && playlist_tracks_url("7").contains("id=7")
    );
    assert!(
        cover_meta_url("albums", "96").contains("/albums/?")
            && cover_meta_url("albums", "96").contains("imagesize=200")
    );
}

#[test]
fn cover_url_chemin_inconnu() {
    let src = Source {
        id: "jm".into(),
        name: "Jamendo".into(),
        kind: SourceKind::Jamendo {
            client_id: Some("abc".into()),
        },
        enabled: true,
    };
    let s = JamendoSource::new(src).unwrap();
    assert_eq!(s.cover_url(""), None);
    assert_eq!(s.cover_url("genre/rock"), None);
    assert_eq!(s.cover_url("track/123"), None);
}

#[test]
fn track_entry_artiste_de_repli() {
    // embedded track without artist_name -> fallback to the parent artist's name
    let t = json!({"id": "44639", "name": "Ta Liberté", "audio": "https://…"});
    let e = track_entry_artist("jm", &t, Some("Fish Bone Rocket")).unwrap();
    assert_eq!(e.name, "Fish Bone Rocket — Ta Liberté");
    assert_eq!(e.uri, "src://jm/track/44639");
    // artist_name takes precedence over the fallback
    let t2 = json!({"id": "1", "name": "X", "artist_name": "A"});
    assert_eq!(
        track_entry_artist("jm", &t2, Some("B")).unwrap().name,
        "A — X"
    );
}
