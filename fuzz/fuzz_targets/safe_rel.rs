#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let s = String::from_utf8_lossy(data);
    if let Ok(r) = auris_sources::smb::safe_rel(&s) {
        // Invariant anti path-traversal : aucun segment ".." ne survit.
        assert!(!r.split('/').any(|seg| seg == ".."), "path traversal: {r}");
        assert!(!r.contains('\\') && !r.contains(':'));
    }
});
