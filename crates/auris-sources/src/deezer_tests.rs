use super::*;
use serde_json::json;

#[test]
fn track_entry_nom_artiste_titre() {
    let t = json!({"id": 3135556, "title": "Harder, Better, Faster, Stronger", "artist": {"name": "Daft Punk"}});
    let e = track_entry("dz", &t).unwrap();
    assert!(e.is_audio);
    assert!(!e.is_dir);
    assert_eq!(e.name, "Daft Punk — Harder, Better, Faster, Stronger");
    assert_eq!(e.uri, "src://dz/track/3135556");
}

#[test]
fn track_entry_remplit_les_meta_833() {
    let t = json!({
        "id": 3135556,
        "title": "Harder, Better, Faster, Stronger",
        "link": "https://www.deezer.com/track/3135556",
        "duration": 224,
        "artist": {"name": "Daft Punk"},
        "album": {"title": "Discovery"}
    });
    let e = track_entry("dz", &t).unwrap();
    let m = e.meta.expect("meta filled (#833)");
    assert_eq!(m.title, "Harder, Better, Faster, Stronger");
    assert_eq!(m.artist, "Daft Punk");
    assert_eq!(m.album, "Discovery");
    assert_eq!(m.duration_secs, Some(224.0));
    assert_eq!(
        m.external_url.as_deref(),
        Some("https://www.deezer.com/track/3135556")
    );
}

#[test]
fn track_entry_sans_album_garde_un_album_vide_833() {
    // album/<id> tracks carry no album object of their own
    let t = json!({
        "id": 3135556,
        "title": "Harder, Better, Faster, Stronger",
        "duration": 224,
        "artist": {"name": "Daft Punk"}
    });
    let e = track_entry("dz", &t).unwrap();
    let m = e.meta.expect("meta filled (#833)");
    assert_eq!(m.album, "");
    assert_eq!(m.artist, "Daft Punk");
    assert_eq!(m.duration_secs, Some(224.0));
    assert_eq!(m.external_url, None);
}

#[test]
fn track_entry_sans_id_rejetee() {
    assert!(track_entry("dz", &json!({"title": "x"})).is_none());
}

#[test]
fn track_entry_format_mp3_extrait_833() {
    // the preview is an MP3 excerpt: the codec is known without opening,
    // the stream parameters are not (#833)
    let t = json!({"id": 3135556, "title": "x", "artist": {"name": "y"}});
    let e = track_entry("dz", &t).unwrap();
    assert_eq!(e.format, Some(AudioFormat::CodecOnly { codec: Codec::Mp3 }));
}

#[test]
fn tracks_of_data() {
    let body = json!({"data": [{"id": 1, "title": "a"}, {"id": 2, "title": "b"}]});
    assert_eq!(tracks_of(&body).len(), 2);
    assert!(tracks_of(&json!({"error": {}})).is_empty());
}

#[test]
fn source_kind_serde() {
    let src: Source =
        serde_json::from_str(r#"{"id":"d","name":"Deezer","enabled":true,"kind":"deezer"}"#)
            .unwrap();
    assert!(matches!(src.kind, SourceKind::Deezer));
    let s = serde_json::to_string(&src).unwrap();
    assert!(s.contains(r#""kind":"deezer""#), "{s}");
}

#[test]
fn racine_ou_chemin_inconnu() {
    // "" would go through the network in list_sync; we only test error routing
    assert!(list_sync("dz", "nimportequoi").is_err());
}
