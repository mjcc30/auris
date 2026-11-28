#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let s = String::from_utf8_lossy(data);
    if let Some((id, path)) = auris_sources::parse_src_uri(&s) {
        // Invariant : un URI parsé doit se reconstituer proprement.
        let re = auris_sources::make_uri(&id, &path);
        let (id2, path2) = auris_sources::parse_src_uri(&re).unwrap();
        assert_eq!((id, path), (id2, path2));
    }
});
