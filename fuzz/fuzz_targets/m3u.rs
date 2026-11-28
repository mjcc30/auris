#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let body = String::from_utf8_lossy(data);
    let base = "http://nas.local/music/";
    let entries = auris_sources::http::parse_m3u(&body, base);
    for e in &entries {
        // Invariant : les entrées m3u sont des fichiers audio avec un URI absolu.
        assert!(e.is_audio);
        assert!(!e.uri.is_empty());
        assert!(e.uri.starts_with("http://") || e.uri.starts_with("https://"));
    }
});
