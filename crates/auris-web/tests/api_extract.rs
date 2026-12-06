//! Integration tests: ZIP archive browsing + extraction endpoints — #152.
//!
//! A local source rooted at a temp dir holds one `.zip` (deflated .dsf member,
//! stored .flac member, nested folder). `GET /api/browse` lists the archive as
//! a folder, entering it lists the members, and `POST /api/sources/{id}/extract`
//! decompresses it next to the archive.

use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use auris_core::Source;
use auris_library::Library;
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;
use auris_updater::{Updater, UpdaterConfig};
use auris_web::{AppState, router};

fn unique_tmp(tag: &str) -> std::path::PathBuf {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!("auris-{tag}-{}-{nanos}-{n}", std::process::id()))
}

fn make_zip(members: &[(&str, &[u8], bool)]) -> Vec<u8> {
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, content, deflate) in members {
        let method = if *deflate {
            zip::CompressionMethod::Deflated
        } else {
            zip::CompressionMethod::Stored
        };
        let opts: zip::write::FileOptions<'_, '_, ()> =
            zip::write::FileOptions::default().compression_method(method);
        w.start_file(*name, opts).unwrap();
        w.write_all(content).unwrap();
    }
    w.finish().unwrap().into_inner()
}

/// Temp root with `album.zip` inside; returns (base_url, root, source_id, dsf).
async fn spawn_server() -> (String, std::path::PathBuf, String, Vec<u8>) {
    let root = unique_tmp("extract");
    let music = root.join("music");
    std::fs::create_dir_all(&music).unwrap();
    let dsf = vec![7u8; 300_000]; // deflates to almost nothing
    let flac = b"fLaC-payload".to_vec();
    let zip = make_zip(&[
        ("01 - Song.dsf", &dsf, true),
        ("02 - Song.flac", &flac, false),
        ("CD2/03 - Live.dsf", &dsf, true),
    ]);
    std::fs::write(music.join("album.zip"), &zip).unwrap();

    let mut src = Source::new_local("local1", music.to_str().unwrap());
    src.id = "local1".into();
    let sources = Arc::new(SourcesManager::new(vec![src]).unwrap());
    let library = Arc::new(Library::open(&root.join("db"), sources.clone()).unwrap());
    let engine = PlayerEngine::start(sources.clone(), None, 80, false);
    let updater = Arc::new(Updater::new(UpdaterConfig {
        repo_owner: "mjcc30".into(),
        repo_name: "auris".into(),
        bin_name: "auris".into(),
        current_version: "0.1.0".into(),
        auto_check: false,
        ..Default::default()
    }));
    let state = AppState::new(engine, library, sources, updater, root.clone());

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, router(state)).await.unwrap();
    });
    (format!("http://{addr}"), root, "local1".to_string(), dsf)
}

fn urlencoding(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[tokio::test]
async fn browse_lists_archive_as_dir_and_its_members() {
    let (base, _root, id, _dsf) = spawn_server().await;
    let http = reqwest::Client::new();

    // root of the source: album.zip is a dir
    let v: serde_json::Value = http
        .get(format!(
            "{base}/api/browse?uri={}",
            urlencoding("src://local1/")
        ))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let zip = v
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["name"] == "album.zip")
        .unwrap();
    assert_eq!(zip["is_dir"], true);
    assert_eq!(zip["is_audio"], false);

    // entering the archive lists members (audio ones kept by the browse filter)
    let v: serde_json::Value = http
        .get(format!(
            "{base}/api/browse?uri={}",
            urlencoding("src://local1/album.zip")
        ))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let arr = v.as_array().unwrap();
    let names: Vec<&str> = arr.iter().map(|e| e["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["CD2", "01 - Song.dsf", "02 - Song.flac"]);
    let dsf = arr.iter().find(|e| e["name"] == "01 - Song.dsf").unwrap();
    assert_eq!(dsf["is_audio"], true);
    assert_eq!(dsf["size"], 300_000);
    let _ = id;
}

#[tokio::test]
async fn extract_decompresses_next_to_the_archive() {
    let (base, root, id, dsf) = spawn_server().await;
    let http = reqwest::Client::new();

    let v: serde_json::Value = http
        .post(format!("{base}/api/sources/{id}/extract"))
        .json(&serde_json::json!({ "uri": "src://local1/album.zip" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(v["files"], 3);
    assert_eq!(v["bytes"], 300_000 * 2 + 12);

    // files landed in music/album/ with the inner structure preserved
    let music = root.join("music");
    assert_eq!(
        std::fs::read(music.join("album/01 - Song.dsf")).unwrap(),
        dsf
    );
    assert_eq!(
        std::fs::read(music.join("album/02 - Song.flac")).unwrap(),
        b"fLaC-payload"
    );
    assert!(music.join("album/CD2/03 - Live.dsf").exists());

    // status endpoint reports done
    let st: serde_json::Value = http
        .get(format!("{base}/api/sources/{id}/extract/status"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(st["done"], true);
    assert_eq!(st["error"], serde_json::Value::Null);

    // extracting a non-archive -> 400
    let resp = http
        .post(format!("{base}/api/sources/{id}/extract"))
        .json(&serde_json::json!({ "uri": "src://local1/" }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 400);

    // unknown source -> 400
    let resp = http
        .post(format!("{base}/api/sources/nope/extract"))
        .json(&serde_json::json!({ "uri": "src://nope/album.zip" }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 400);
}
