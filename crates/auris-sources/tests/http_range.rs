//! #318: a HTTP server answering 200 (whole body) to a Range request with
//! offset > 0 would shift every byte read afterwards — the decoder then sees
//! garbage ("skipping junk", "invalid main_data_begin"). `range_status_ok`
//! rejects that case so the error is explicit instead of a corrupted stream.

use auris_sources::http::range_status_ok;
use reqwest::StatusCode;

#[test]
fn partial_content_toujours_accepte() {
    assert!(range_status_ok(StatusCode::PARTIAL_CONTENT, 0));
    assert!(range_status_ok(StatusCode::PARTIAL_CONTENT, 1_048_576));
    assert!(range_status_ok(StatusCode::PARTIAL_CONTENT, u64::MAX - 1));
}

#[test]
fn ok_200_accepte_seulement_offset_zero() {
    // offset 0: the 200 body IS the whole file, usable as-is
    assert!(range_status_ok(StatusCode::OK, 0));
    // offset > 0: the body starts at byte 0, not at `offset` -> reject
    assert!(!range_status_ok(StatusCode::OK, 1));
    assert!(!range_status_ok(StatusCode::OK, 1_048_576));
}

#[test]
fn autres_statuts_rejetes() {
    for st in [
        StatusCode::NOT_FOUND,
        StatusCode::FORBIDDEN,
        StatusCode::INTERNAL_SERVER_ERROR,
        StatusCode::MOVED_PERMANENTLY,
    ] {
        assert!(!range_status_ok(st, 0), "{st}");
        assert!(!range_status_ok(st, 42), "{st}");
    }
}
