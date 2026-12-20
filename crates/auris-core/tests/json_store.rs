//! #837/#842: `json_store::save` must really write the file. The cargo-mutants
//! FnValue survivor on `save` (body replaced with `Ok(())`) writes nothing
//! and fails the on-disk read below.

use auris_core::json_store::{load, save};

#[test]
fn save_writes_the_file_and_load_reads_it_back_837() {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "auris-json-store-test-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("state.json");

    let value = vec![String::from("track-a"), String::from("track-b")];
    save(&path, &value).unwrap();

    // Read the file straight from disk: a save that writes nothing (the
    // Ok(()) body-replacement mutant) fails here.
    let raw = std::fs::read_to_string(&path).expect("save must write the file");
    assert!(raw.contains("track-a"), "unexpected content: {raw}");

    let back: Vec<String> = load(&path).unwrap();
    assert_eq!(back, value);

    std::fs::remove_dir_all(&dir).ok();
}
