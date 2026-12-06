//! #316 — SourceKind::Youtube devient une variante struct avec une `quality`
//! (sélecteur de format yt-dlp : "auto" = bestaudio, ou un itag "140"/"251"…).
//! La désérialisation de l'ancien JSON `"kind":"youtube"` doit continuer à
//! fonctionner (quality par défaut "auto").

use auris_core::{Source, SourceKind};

#[test]
fn youtube_sans_quality_explicite_default_auto() {
    let src: Source =
        serde_json::from_str(r#"{"id":"yt","name":"YouTube","enabled":true,"kind":"youtube"}"#)
            .unwrap();
    match src.kind {
        SourceKind::Youtube { quality } => assert_eq!(quality, "auto"),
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
        SourceKind::Youtube { quality } => assert_eq!(quality, "251"),
        other => panic!("kind inattendu: {other:?}"),
    }
    let s = serde_json::to_string(&src).unwrap();
    assert!(s.contains(r#""kind":"youtube""#), "{s}");
    assert!(s.contains(r#""quality":"251""#), "{s}");
}
