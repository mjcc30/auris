use super::*;
use serde_json::json;

#[test]
fn item_dir_nomme_avec_createur() {
    let doc =
        json!({"identifier": "KindOfBlue", "title": "Kind of Blue", "creator": "Miles Davis"});
    let e = item_dir("arc", &doc).unwrap();
    assert!(e.is_dir);
    assert_eq!(e.name, "Kind of Blue — Miles Davis");
    assert_eq!(e.uri, "src://arc/item/KindOfBlue");
}

#[test]
fn item_dir_sans_createur() {
    let doc = json!({"identifier": "x", "title": "Solo"});
    assert_eq!(item_dir("arc", &doc).unwrap().name, "Solo");
    assert!(item_dir("arc", &json!({"title": "no id"})).is_none());
}

#[test]
fn item_files_liste_dsd_et_filtre_non_audio() {
    // #150: .dsf/.dff are listed (auris_core::is_audio_file), covers are not.
    let files = json!([
        {"name": "01 - So What.mp3", "size": "8000000"},
        {"name": "track01.dsf", "size": "50000000"},
        {"name": "album.dff"},
        {"name": "cover.jpg"},
        {"name": "notes.txt"},
        {"name": "archive.m3u"}
    ]);
    let files = files.as_array().unwrap();
    let out = files_to_entries("arc", "KindOfBlue", files);
    let names: Vec<&str> = out.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["01 - So What.mp3", "album.dff", "track01.dsf"]);
    assert!(out.iter().all(|e| e.is_audio && !e.is_dir));
    assert_eq!(out[0].uri, "src://arc/file/KindOfBlue/01 - So What.mp3");
    assert_eq!(out[0].size, Some(8000000));
    assert_eq!(out[1].size, None); // album.dff without a size field
}

#[test]
fn archive_id_depuis_url_ou_identifier() {
    assert_eq!(
            archive_id_from_query(
                "https://archive.org/details/08-metallica-the-call-of-ktulu-instrumental/some-file.flac"
            ),
            Some("08-metallica-the-call-of-ktulu-instrumental".to_string())
        );
    assert_eq!(
        archive_id_from_query("https://archive.org/download/KindOfBlue/01.mp3"),
        Some("KindOfBlue".to_string())
    );
    assert_eq!(
        archive_id_from_query("voir https://archive.org/details/KindOfBlue?x=1"),
        Some("KindOfBlue".to_string())
    );
    assert_eq!(
        archive_id_from_query("identifier:KindOfBlue"),
        Some("KindOfBlue".to_string())
    );
    assert_eq!(archive_id_from_query("metallica"), None);
    assert_eq!(archive_id_from_query("identifier:"), None);
    assert_eq!(archive_id_from_query("https://example.com/details/x"), None);
}

#[test]
fn build_queries_multi_strategies() {
    // exact phrase first, then all terms, then any term
    assert_eq!(
        build_queries("kind of blue"),
        vec![
            "\"kind of blue\" AND mediatype:audio".to_string(),
            "kind AND of AND blue AND mediatype:audio".to_string(),
            "(kind OR of OR blue) AND mediatype:audio".to_string(),
        ]
    );
    // single term: just the phrase
    assert_eq!(
        build_queries("metallica"),
        vec!["\"metallica\" AND mediatype:audio".to_string()]
    );
    // advanced syntax passed through as-is (#150: format:flac)
    assert_eq!(
        build_queries("metallica format:flac"),
        vec!["metallica format:flac AND mediatype:audio".to_string()]
    );
    // mediatype already pinned: not duplicated
    assert_eq!(
        build_queries("format:dsf mediatype:audio"),
        vec!["format:dsf mediatype:audio".to_string()]
    );
}

#[test]
fn pct_encode() {
    assert_eq!(pct("My Song.mp3"), "My%20Song.mp3");
    assert_eq!(pct("a+b&c"), "a%2Bb%26c");
    assert_eq!(pct("déjà.flac"), "d%C3%A9j%C3%A0.flac");
    // an archive.org file's sub-folders keep their '/'
    assert_eq!(pct_path("Mishary/01.mp3"), "Mishary/01.mp3");
    assert_eq!(pct_path("A B/C d.flac"), "A%20B/C%20d.flac");
}

#[test]
fn source_kind_serde() {
    let src: Source =
        serde_json::from_str(r#"{"id":"a","name":"Archive","enabled":true,"kind":"archive"}"#)
            .unwrap();
    assert!(matches!(src.kind, SourceKind::Archive));
    let s = serde_json::to_string(&src).unwrap();
    assert!(s.contains(r#""kind":"archive""#), "{s}");
}

#[test]
fn cover_url_item() {
    let src: Source =
        serde_json::from_str(r#"{"id":"ar","name":"Archive","enabled":true,"kind":"archive"}"#)
            .unwrap();
    let s = ArchiveSource::new(src).unwrap();
    assert_eq!(
        s.cover_url("item/My-Item_2020"),
        Some(format!("{API}/services/img/My-Item_2020"))
    );
    assert_eq!(s.cover_url(""), None);
    assert_eq!(s.cover_url("popular"), None);
}

#[test]
fn racine_listing() {
    let entries = list_sync("arc", "").unwrap();
    assert_eq!(entries.len(), 2);
    assert!(entries.iter().all(|e| e.is_dir));
}
