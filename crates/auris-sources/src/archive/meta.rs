//! Track tags of an archive.org file (#664): its own tags when the uploader
//! filled them, else the item's creator, the file's folder and its name.

use auris_core::EntryMeta;
use serde_json::Value;

/// What an item says about all its files.
pub(super) struct ItemInfo {
    pub(super) id: String,
    creator: String,
    title: String,
    year: Option<u32>,
}

/// `creator` is a string or an array of strings in archive.org metadata.
fn first_str(v: Option<&Value>) -> Option<&str> {
    match v? {
        Value::String(s) => Some(s.as_str()),
        Value::Array(a) => a.iter().find_map(|x| x.as_str()),
        _ => None,
    }
}

/// A year from `"1984"`, `"1984-05-01"` or `1984`.
fn year_of(v: Option<&Value>) -> Option<u32> {
    let v = v?;
    v.as_u64()
        .and_then(|y| u32::try_from(y).ok())
        .or_else(|| first_str(Some(v))?.trim().get(..4)?.parse().ok())
}

impl ItemInfo {
    /// `year` only: an item's `date` is usually its upload date.
    pub(super) fn from_metadata(id: &str, metadata: &Value) -> Self {
        let s = |k| first_str(metadata.get(k)).unwrap_or("").trim().to_string();
        Self {
            id: id.to_string(),
            creator: s("creator"),
            title: s("title"),
            year: year_of(metadata.get("year")),
        }
    }
}

/// `"216.49"` seconds, `"03:36"` or `"1:02:03"`.
pub(super) fn parse_length(s: &str) -> Option<f64> {
    s.trim()
        .split(':')
        .try_fold(0.0, |acc, p| {
            Some(acc * 60.0 + p.trim().parse::<f64>().ok()?)
        })
        .filter(|d| d.is_finite() && *d > 0.0)
}

/// `"7"` or `"01/10"`.
pub(super) fn parse_track(s: &str) -> Option<u32> {
    s.split('/').next()?.trim().parse().ok()
}

const SEPARATORS: [char; 6] = [' ', '.', '-', '_', ')', '\u{2013}'];

/// Track number and title from a file path: `"dir/02 - Artist - Title.flac"`
/// gives `(Some(2), "Title")`. A 4-digit name (`"1979"`) is a title.
pub(super) fn title_from_name(name: &str, creator: &str) -> (Option<u32>, String) {
    let base = name.rsplit('/').next().unwrap_or(name);
    let stem = base.rsplit_once('.').map_or(base, |(s, _)| s);
    let digits = stem.len() - stem.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let (num, rest) = match stem[digits..].strip_prefix(SEPARATORS) {
        Some(r) if (1..=3).contains(&digits) && !r.trim_start_matches(SEPARATORS).is_empty() => (
            stem[..digits].parse().ok(),
            r.trim_start_matches(SEPARATORS),
        ),
        _ => (None, stem),
    };
    let without_artist = rest
        .get(..creator.len())
        .filter(|p| !creator.is_empty() && p.eq_ignore_ascii_case(creator))
        .and_then(|_| rest[creator.len()..].strip_prefix([' ', '-', '\u{2013}']))
        .map(|r| r.trim_start_matches([' ', '-', '\u{2013}']))
        .filter(|r| !r.is_empty());
    (num, without_artist.unwrap_or(rest).trim().to_string())
}

/// Tags of one file of `item`: the file's own tags win, then its name, its
/// folder and the item's creator and title.
pub(super) fn file_meta(item: &ItemInfo, file: &Value, name: &str) -> EntryMeta {
    let tag = |k| {
        first_str(file.get(k))
            .map(str::trim)
            .filter(|v| !v.is_empty())
    };
    let artist = tag("artist").or(tag("creator")).unwrap_or(&item.creator);
    let (num, title) = title_from_name(name, artist);
    let folder = name
        .rsplit_once('/')
        .and_then(|(dir, _)| dir.rsplit('/').next());
    EntryMeta {
        title: tag("title").map_or(title, str::to_string),
        artist: artist.to_string(),
        album: tag("album").or(folder).unwrap_or(&item.title).to_string(),
        duration_secs: tag("length").and_then(parse_length),
        track_number: tag("track").and_then(parse_track).or(num),
        year: year_of(file.get("year")).or(item.year),
        external_url: Some(format!("https://archive.org/details/{}", item.id)),
    }
}

#[cfg(test)]
#[path = "meta_tests.rs"]
mod tests;
