//! #316 — SourceKind::Youtube becomes a struct variant with a `quality` field
//! (yt-dlp format selector: "auto" = bestaudio, or an itag "140"/"251"...).
//! Deserializing the legacy JSON `"kind":"youtube"` must keep working
//! (default quality "auto").

use auris_core::{Source, SourceKind};

#[test]
fn youtube_sans_quality_explicite_default_auto() {
    let src: Source =
        serde_json::from_str(r#"{"id":"yt","name":"YouTube","enabled":true,"kind":"youtube"}"#)
            .unwrap();
    match src.kind {
        SourceKind::Youtube { quality, .. } => assert_eq!(quality, "auto"),
        other => panic!("kind inattendu: {other:?}"),
    }
}

#[test]
fn youtube_quality_explicite_roundtrip() {
    let src: Source = serde_json::from_str(
        r#"{"id":"yt","name":"YouTube","enabled":true,"kind":"youtube","quality":"251"}"#,
    )
    .unwrap();
    match &src.kind {
        SourceKind::Youtube { quality, .. } => assert_eq!(quality, "251"),
        other => panic!("kind inattendu: {other:?}"),
    }
    let s = serde_json::to_string(&src).unwrap();
    assert!(s.contains(r#""kind":"youtube""#), "{s}");
    assert!(s.contains(r#""quality":"251""#), "{s}");
}

#[test]
fn youtube_music_only_default_true() {
    let src: Source =
        serde_json::from_str(r#"{"id":"yt","name":"YouTube","enabled":true,"kind":"youtube"}"#)
            .unwrap();
    match src.kind {
        SourceKind::Youtube { music_only, .. } => assert!(music_only),
        other => panic!("unexpected kind: {other:?}"),
    }
}

#[test]
fn youtube_music_only_explicit_false_roundtrip() {
    let src: Source = serde_json::from_str(
        r#"{"id":"yt","name":"YouTube","enabled":true,"kind":"youtube","music_only":false}"#,
    )
    .unwrap();
    match &src.kind {
        SourceKind::Youtube { music_only, .. } => assert!(!music_only),
        other => panic!("unexpected kind: {other:?}"),
    }
    let s = serde_json::to_string(&src).unwrap();
    assert!(s.contains(r#""music_only":false"#), "{s}");
}
