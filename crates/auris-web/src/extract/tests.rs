//! Tests for the extraction progress hub (#152).

use super::*;

#[test]
fn hub_starts_empty_and_stores_latest_progress() {
    let hub = ExtractHub::default();
    assert!(hub.get().is_none());

    hub.set(ExtractProgress {
        uri: "src://t/album.zip".into(),
        bytes_done: 10,
        bytes_total: 100,
        done: false,
        error: None,
    });
    let p = hub.get().unwrap();
    assert_eq!(p.bytes_done, 10);
    assert!(!p.done);

    hub.set(ExtractProgress {
        uri: "src://t/album.zip".into(),
        bytes_done: 100,
        bytes_total: 100,
        done: true,
        error: None,
    });
    let p = hub.get().unwrap();
    assert!(p.done);
    assert_eq!(p.bytes_done, p.bytes_total);
}
