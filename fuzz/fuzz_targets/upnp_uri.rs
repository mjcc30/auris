#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let s = String::from_utf8_lossy(data);
    if let Some((uuid, path)) = auris_sources::upnp::parse_upnp_uri(&s) {
        assert!(!uuid.is_empty());
        let _ = path;
    }
});
