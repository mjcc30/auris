use serde_json::json;

use super::*;

const JONI: &str = "Joni Mitchell - Blue (DCC Gold, GZS 1132)  DSD128/01 All I Want.dsf";

fn joni_item() -> Value {
    json!({
        "identifier": "joni-mitchell-blue-sacd-dsd128-1971-2023",
        "creator": "Joni Mitchell",
        "title": "Joni Mitchell – Blue DCC Compact Classics – GZS-1132, Reprise Records – GZS-1132 SACD DSD128",
        "date": "2023-07-26",
    })
}

#[test]
fn untagged_file_takes_item_creator_and_its_file_name_664() {
    // Real item: no tag on any of its .dsf files.
    let item = ItemInfo::from_metadata("joni-mitchell-blue-sacd-dsd128-1971-2023", &joni_item());
    let m = file_meta(&item, &json!({ "name": JONI, "format": "DSD" }), JONI);
    assert_eq!(m.title, "All I Want");
    assert_eq!(m.artist, "Joni Mitchell");
    assert_eq!(m.album, "Joni Mitchell - Blue (DCC Gold, GZS 1132)  DSD128");
    assert_eq!(m.track_number, Some(1));
    assert_eq!(m.duration_secs, None);
    assert_eq!(
        m.year, None,
        "the item date is its upload date, not the album year"
    );
    assert_eq!(
        m.external_url.as_deref(),
        Some("https://archive.org/details/joni-mitchell-blue-sacd-dsd128-1971-2023")
    );
}

#[test]
fn file_tags_win_over_the_file_name_664() {
    let item = ItemInfo::from_metadata(
        "rtl",
        &json!({ "creator": ["Metallica", "Other"], "title": "RTL rip", "year": "1984" }),
    );
    let f = json!({
        "name": "02 - Metallica - Ride The Lightning.flac",
        "title": "Ride the Lightning",
        "artist": "Metallica",
        "album": "Ride the Lightning",
        "track": "02/08",
        "length": "396.87",
    });
    let m = file_meta(&item, &f, "02 - Metallica - Ride The Lightning.flac");
    assert_eq!(m.title, "Ride the Lightning");
    assert_eq!(m.album, "Ride the Lightning");
    assert_eq!(m.track_number, Some(2));
    assert_eq!(m.duration_secs, Some(396.87));
    assert_eq!(m.year, Some(1984));
}

#[test]
fn file_name_drops_number_and_artist_prefix_664() {
    assert_eq!(
        title_from_name("02 - Metallica - Ride The Lightning.flac", "Metallica"),
        (Some(2), "Ride The Lightning".into())
    );
    assert_eq!(
        title_from_name("dir/03. Little Green.dsf", ""),
        (Some(3), "Little Green".into())
    );
    assert_eq!(title_from_name("1979.mp3", ""), (None, "1979".into()));
    assert_eq!(title_from_name("Intro.flac", "x"), (None, "Intro".into()));
}

#[test]
fn length_and_track_formats_664() {
    assert_eq!(parse_length("216.49"), Some(216.49));
    assert_eq!(parse_length("03:36"), Some(216.0));
    assert_eq!(parse_length("1:02:03"), Some(3723.0));
    assert_eq!(parse_length("n/a"), None);
    assert_eq!(parse_track("7"), Some(7));
    assert_eq!(parse_track("01/10"), Some(1));
    assert_eq!(parse_track(""), None);
}
