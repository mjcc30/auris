//! Tests of the pure parsers fuzzed in `fuzz/` (same invariants, runnable
//! on stable via `cargo test`).

use auris_sources::{
    http::parse_m3u, http_raw::Url, live::parse_stream_title, make_uri, parse_src_uri,
    percent_decode, smb::safe_rel, upnp::parse_upnp_uri,
};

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

/// "Hostile" inputs found by the fuzzer (libFuzzer): no parser
/// must panic, even on truncated UTF-8 / continuation bytes.
#[test]
fn parsers_ne_paniquent_pas_sur_utf8_tronque() {
    let nasty = String::from_utf8_lossy(&[b'%', 0x01, 0xE7, b' ', 0x80, 0xBF, b'%', b'A']);
    // fuzz regression percent_decode: '%' + continuation byte (char boundary)
    let _ = percent_decode(&nasty);
    let _ = percent_decode("%\u{FFFD}");
    assert_eq!(percent_decode("%41"), "A");

    let _ = parse_src_uri(&format!("src://nas/{nasty}"));
    let _ = make_uri("nas", &nasty);
    let _ = Url::parse(&format!("http://{nasty}:8080/p%41"));
    let _ = parse_m3u(
        &format!("#EXTINF:-1,t\nhttp://x/{nasty}\n{nasty}\n"),
        "http://x/",
    );
    let _ = parse_stream_title(&[b'S', b't', 0xEF, 0xBF, b'%', 0x80, b'\'']);
    let _ = parse_upnp_uri(&format!("upnp://http://{nasty}:80/desc.xml/o%2"));
    let _ = safe_rel(&nasty);
}

/// The title ends at `';`: an apostrophe inside it is part of the title (#672).
#[test]
fn stream_title_keeps_its_apostrophes() {
    for (meta, title) in [
        (
            "StreamTitle='The Police - Don't Stand So Close To Me';StreamUrl='';",
            "The Police - Don't Stand So Close To Me",
        ),
        (
            "StreamTitle='Guns N' Roses - Paradise City';\0\0",
            "Guns N' Roses - Paradise City",
        ),
        (
            "StreamTitle='Dire Straits - Walkin'';",
            "Dire Straits - Walkin'",
        ),
        // no final `;`: only the closing quote goes
        ("StreamTitle='Guns N' Roses'\0\0", "Guns N' Roses"),
        ("StreamTitle='Don't Stop", "Don't Stop"),
    ] {
        assert_eq!(parse_stream_title(meta.as_bytes()).as_deref(), Some(title));
    }
}

#[test]
fn url_parse_rejette_host_vide_et_port_invalide() {
    assert!(Url::parse("http://:80/").is_err());
    assert!(Url::parse("http://").is_err());
    assert!(Url::parse("http://host:0/x").is_err());
    assert!(Url::parse("http://host:abc/x").is_err());
    assert!(Url::parse("http://nas.local:5005/music/a.flac").is_ok());
}

#[test]
fn upnp_uri_sans_id_ne_panique_pas() {
    // fuzz regression: "upnp://loc/" panicked on id[1..] with an empty id
    assert!(parse_upnp_uri("upnp://loc/").is_none());
    assert!(parse_upnp_uri("upnp:///x").is_none());
    assert!(parse_upnp_uri("upnp://").is_none());
    let (loc, id) = parse_upnp_uri("upnp://loc/0/1").unwrap();
    assert_eq!(loc, "loc");
    assert_eq!(id, "0/1");
}
