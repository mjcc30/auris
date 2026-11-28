//! Tests des parsers purs fuzzés dans `fuzz/` (mêmes invariants, exécutables
//! sur stable via `cargo test`).

use auris_sources::{http::parse_m3u, smb::safe_rel};

#[test]
fn m3u_extinf_et_relatif() {
    let body = "#EXTM3U\n#EXTINF:123,Artiste - Titre\nhttp://nas.local/a.flac\nrel/b.ogg\n# commentaire\n\n";
    let e = parse_m3u(body, "http://nas.local/music");
    assert_eq!(e.len(), 2);
    assert_eq!(e[0].name, "Artiste - Titre");
    assert_eq!(e[0].uri, "http://nas.local/a.flac");
    assert_eq!(e[1].name, "b.ogg");
    assert_eq!(e[1].uri, "http://nas.local/music/rel/b.ogg");
    assert!(e.iter().all(|x| x.is_audio && !x.is_dir));
}

#[test]
fn safe_rel_anti_path_traversal() {
    assert!(safe_rel("../etc/passwd").is_err());
    assert!(safe_rel("a/../../b").is_err());
    assert!(safe_rel("a\\b").is_err());
    assert!(safe_rel("C:/x").is_err());
    assert_eq!(safe_rel("a/b/c.flac").unwrap(), "a/b/c.flac");
    assert_eq!(safe_rel("/a/b/").unwrap(), "a/b");
}
