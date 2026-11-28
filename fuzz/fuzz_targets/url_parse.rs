#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let s = String::from_utf8_lossy(data);
    if let Ok(u) = auris_sources::http_raw::Url::parse(&s) {
        // Invariant : une URL acceptée a un host non vide et un port valide.
        assert!(!u.host.is_empty());
        assert!(u.port > 0);
        assert!(u.path.starts_with('/'));
    }
});
