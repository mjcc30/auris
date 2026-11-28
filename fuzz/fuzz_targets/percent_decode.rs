#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let s = String::from_utf8_lossy(data);
    let out = auris_sources::percent_decode(&s);
    // Invariant : le décodage ne panique jamais, même sur du UTF-8 tronqué.
    let _ = auris_sources::percent_decode(&out);
});
