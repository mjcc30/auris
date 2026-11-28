#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let s = String::from_utf8_lossy(data);
    if let Some((id, path)) = auris_sources::parse_src_uri(&s) {
        // Invariant : make_uri produit un URI re-parsable avec le même id
        // (l'id ne contient pas de '/'). Le chemin peut être normalisé
        // (trim des '/'), donc on ne compare pas les chemins.
        let re = auris_sources::make_uri(&id, &path);
        let (id2, _path2) =
            auris_sources::parse_src_uri(&re).expect("make_uri produit un src:// valide");
        assert_eq!(id, id2);
    }
});
