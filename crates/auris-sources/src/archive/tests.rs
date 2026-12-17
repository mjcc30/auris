use super::*;
use serde_json::json;

fn kob() -> meta::ItemInfo {
    meta::ItemInfo::from_metadata("KindOfBlue", &json!({"creator": "Miles Davis"}))
}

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
    let out = files_to_entries("arc", &kob(), files, None);
    let names: Vec<&str> = out.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["01 - So What.mp3", "album.dff", "track01.dsf"]);
    assert!(out.iter().all(|e| e.is_audio && !e.is_dir));
    assert_eq!(out[0].uri, "src://arc/file/KindOfBlue/01 - So What.mp3");
    assert_eq!(out[0].size, Some(8000000));
    assert_eq!(out[1].size, None); // album.dff without a size field
    // #664: tags from the file name and the item
    let m = out[0].meta.as_ref().unwrap();
    assert_eq!(
        (m.title.as_str(), m.artist.as_str()),
        ("So What", "Miles Davis")
    );
    assert_eq!(m.track_number, Some(1));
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
    // #664: a playing file shows its item's cover
    assert_eq!(
        s.cover_url("file/My-Item_2020/CD 1/01 Intro.flac"),
        Some(format!("{API}/services/img/My-Item_2020"))
    );
    assert_eq!(s.cover_url("file/"), None);
}

#[test]
fn racine_listing() {
    let entries = list_sync("arc", "").unwrap();
    assert_eq!(entries.len(), 2);
    assert!(entries.iter().all(|e| e.is_dir));
}

#[test]
fn files_to_entries_filtre_format_551() {
    let files = json!([
        {"name": "01 - So What.flac", "size": "40000000"},
        {"name": "01 - So What.mp3", "size": "8000000"},
        {"name": "track01.dsf"},
        {"name": "album.dff"},
        {"name": "notes.txt"}
    ]);
    let files = files.as_array().unwrap();
    // no filter: everything audio (#150 behavior preserved)
    let all = files_to_entries("arc", &kob(), files, None);
    assert_eq!(all.len(), 4);
    // flac only
    let flac = files_to_entries("arc", &kob(), files, Some("flac"));
    assert_eq!(flac.len(), 1);
    assert_eq!(flac[0].name, "01 - So What.flac");
    assert_eq!(flac[0].uri, "src://arc/file/KindOfBlue/01 - So What.flac");
    // mp3 only
    let mp3 = files_to_entries("arc", &kob(), files, Some("mp3"));
    assert_eq!(mp3.len(), 1);
    assert_eq!(mp3[0].name, "01 - So What.mp3");
    // DSD group
    let dsd = files_to_entries("arc", &kob(), files, Some("dsf-dff"));
    let names: Vec<&str> = dsd.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["album.dff", "track01.dsf"]);
    // unknown format: empty
    assert!(files_to_entries("arc", &kob(), files, Some("ogg")).is_empty());
}

#[test]
fn split_item_rel_avec_query_format_551() {
    assert_eq!(
        split_item_rel("KindOfBlue"),
        ("KindOfBlue".to_string(), None)
    );
    assert_eq!(
        split_item_rel("KindOfBlue?format=flac"),
        ("KindOfBlue".to_string(), Some("flac".to_string()))
    );
    assert_eq!(
        split_item_rel("KindOfBlue?format=DSF-DFF"),
        ("KindOfBlue".to_string(), Some("dsf-dff".to_string()))
    );
    assert_eq!(
        split_item_rel("KindOfBlue?foo=1&format=mp3"),
        ("KindOfBlue".to_string(), Some("mp3".to_string()))
    );
    assert_eq!(
        split_item_rel("KindOfBlue?foo=1"),
        ("KindOfBlue".to_string(), None)
    );
}

#[test]
fn format_matches_ext_551() {
    assert!(format_matches("flac", "01 - So What.FLAC"));
    assert!(format_matches("flac", "a/b/c.flac"));
    assert!(!format_matches("flac", "a.mp3"));
    assert!(format_matches("dsf-dff", "x.dsf"));
    assert!(format_matches("dsf-dff", "x.DFF"));
    assert!(!format_matches("dsf-dff", "x.flac"));
    assert!(!format_matches("flac", "noext"));
}

#[test]
fn should_invalidate_cache_551() {
    assert!(should_invalidate_cache(
        "GET https://archive.org/download/x/y.flac: HTTP 503"
    ));
    assert!(should_invalidate_cache("... HTTP 404"));
    assert!(should_invalidate_cache("... HTTP 410"));
    assert!(!should_invalidate_cache("... HTTP 401"));
    assert!(!should_invalidate_cache("... HTTP 500"));
    assert!(!should_invalidate_cache("timeout"));
}

/// Serialises the tests that point AURIS_DATA_DIR at their own cache.
static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The download service stats a track before copying it (#665).
#[test]
fn stat_fichier_d_un_item_665() {
    let _env = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("auris-stat-{}-665", std::process::id()));
    let old = std::env::var_os("AURIS_DATA_DIR");
    unsafe { std::env::set_var("AURIS_DATA_DIR", &dir) };
    let p = cache_path("Kind").expect("cache_path with AURIS_DATA_DIR");
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(
        &p,
        json!({"files": [{"name": "cd1/01 - So What.flac", "size": "42", "title": "So What"}]})
            .to_string(),
    )
    .unwrap();

    let src: Source =
        serde_json::from_str(r#"{"id":"ar","name":"Archive","enabled":true,"kind":"archive"}"#)
            .unwrap();
    let s = ArchiveSource::new(src).unwrap();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let found = rt.block_on(s.stat("file/Kind/cd1/01 - So What.flac"));
    let missing = rt.block_on(s.stat("file/Kind/nope.flac"));

    match old {
        Some(v) => unsafe { std::env::set_var("AURIS_DATA_DIR", v) },
        None => unsafe { std::env::remove_var("AURIS_DATA_DIR") },
    }
    let _ = std::fs::remove_dir_all(&dir);
    let e = found.unwrap().expect("a listed file must stat");
    assert_eq!(e.uri, "src://ar/file/Kind/cd1/01 - So What.flac");
    assert_eq!(e.size, Some(42));
    assert_eq!(e.meta.unwrap().title, "So What");
    assert!(missing.unwrap().is_none());
}

#[test]
fn invalidate_item_cache_supprime_le_fichier_551() {
    let _env = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    // Edition 2024: set_var is unsafe (see youtube.rs).
    let dir = std::env::temp_dir().join(format!("auris-cache-inv-{}-551", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let old = std::env::var_os("AURIS_DATA_DIR");
    unsafe { std::env::set_var("AURIS_DATA_DIR", &dir) };
    let p = cache_path("ItemMort").expect("cache_path with AURIS_DATA_DIR");
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(&p, "{}").unwrap();
    assert!(p.exists());
    invalidate_item_cache("ItemMort");
    assert!(!p.exists(), "cache file must be removed");
    // idempotent: no panic when the file is already gone
    invalidate_item_cache("ItemMort");
    match old {
        Some(v) => unsafe { std::env::set_var("AURIS_DATA_DIR", v) },
        None => unsafe { std::env::remove_var("AURIS_DATA_DIR") },
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn stat_item_est_un_dossier_551() {
    // "play all" on an archive item relies on stat(item/<id>).is_dir — the
    // default fallback (listing the parent `item`) errored, so the folder
    // was treated as a file and playback failed with InvalidUri (#551).
    let src: Source =
        serde_json::from_str(r#"{"id":"ar","name":"Archive","enabled":true,"kind":"archive"}"#)
            .unwrap();
    let s = ArchiveSource::new(src).unwrap();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let e = rt
        .block_on(s.stat("item/KindOfBlue"))
        .unwrap()
        .expect("item/<id> must stat as Some");
    assert!(e.is_dir);
    assert_eq!(e.uri, "src://ar/item/KindOfBlue");
    // with a format query: still a dir, and the query is preserved in the uri
    let e = rt
        .block_on(s.stat("item/KindOfBlue?format=flac"))
        .unwrap()
        .expect("item/<id>?format=… must stat as Some");
    assert!(e.is_dir);
    assert_eq!(e.uri, "src://ar/item/KindOfBlue?format=flac");
    // other folders keep the default (None)
    assert!(rt.block_on(s.stat("popular")).unwrap().is_none());
}
