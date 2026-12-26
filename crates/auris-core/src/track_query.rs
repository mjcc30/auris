//! Answers about many tracks: the values of a tag, totals and orders (#1096).

use std::borrow::Cow;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use crate::{Tag, Track, fold};

/// The values of the tag, "" for a track without it. `None`: a tag that no
/// track has.
fn values_or_empty(tag: Option<Tag>, t: &Track) -> Vec<Cow<'_, str>> {
    let values = tag.map_or(Vec::new(), |tag| tag.values(t));
    if values.is_empty() {
        vec![Cow::Borrowed("")]
    } else {
        values
    }
}

/// The values of the last of `columns` under each value of those before it, the
/// outermost first, once each and sorted. A row has a value for each column.
pub fn distinct_values<'a>(
    tracks: impl IntoIterator<Item = &'a Track>,
    columns: &[Option<Tag>],
) -> BTreeSet<Vec<String>> {
    let mut rows = BTreeSet::new();
    for t in tracks {
        let mut of_track: Vec<Vec<String>> = vec![Vec::with_capacity(columns.len())];
        for &column in columns {
            let values = values_or_empty(column, t);
            of_track = of_track
                .iter()
                .flat_map(|row| {
                    values.iter().map(move |v| {
                        let mut row = row.clone();
                        row.push(v.to_string());
                        row
                    })
                })
                .collect();
        }
        rows.extend(of_track);
    }
    rows
}

/// How many songs, and for how long.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Totals {
    pub songs: usize,
    pub seconds: f64,
}

impl Totals {
    fn add(&mut self, t: &Track) {
        self.songs += 1;
        self.seconds += t.duration_secs.unwrap_or(0.0);
    }
}

pub fn totals<'a>(tracks: impl IntoIterator<Item = &'a Track>) -> Totals {
    let mut all = Totals::default();
    tracks.into_iter().for_each(|t| all.add(t));
    all
}

/// Totals for each value of the tag; a track with two values counts in both.
pub fn totals_by<'a>(
    tracks: impl IntoIterator<Item = &'a Track>,
    group: Option<Tag>,
) -> BTreeMap<String, Totals> {
    let mut groups: BTreeMap<String, Totals> = BTreeMap::new();
    for t in tracks {
        for value in values_or_empty(group, t) {
            groups.entry(value.into_owned()).or_default().add(t);
        }
    }
    groups
}

/// What tracks are sorted by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackOrder {
    Tag(Tag),
    /// Date the track entered the library.
    Added,
    /// Date of the file.
    Modified,
}

/// Sorts, keeping the order of equals. Track and disc numbers and dates count as
/// numbers; a missing value comes first.
pub fn sort_tracks(tracks: &mut [&Track], order: TrackOrder, descending: bool) {
    fn key(t: &Track, order: TrackOrder) -> (i64, String) {
        let number = |n: Option<u32>| (n.map_or(-1, i64::from), String::new());
        match order {
            TrackOrder::Added => (t.added_at, String::new()),
            TrackOrder::Modified => (t.modified_at.unwrap_or(i64::MIN), String::new()),
            TrackOrder::Tag(Tag::Track) => number(t.track_number),
            TrackOrder::Tag(Tag::Disc) => number(t.disc_number),
            TrackOrder::Tag(Tag::Date) => number(t.year),
            TrackOrder::Tag(tag) => {
                let value = tag.values(t).into_iter().next().unwrap_or_default();
                (0, fold(&value))
            }
        }
    }
    if descending {
        tracks.sort_by_cached_key(|t| Reverse(key(t, order)));
    } else {
        tracks.sort_by_cached_key(|t| key(t, order));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(artist: &str, year: Option<u32>, number: u32, genre: Option<&str>) -> Track {
        let mut t = Track::new(format!("src://a/{artist}{number}.flac"), "a".into());
        t.artist = artist.into();
        t.year = year;
        t.track_number = Some(number);
        t.genre = genre.map(str::to_string);
        t.duration_secs = Some(10.0);
        t
    }

    fn tracks() -> Vec<Track> {
        vec![
            track("b", Some(2000), 10, Some("Rock; Pop")),
            track("A", Some(2000), 2, Some("Rock")),
            track("b", None, 9, None),
        ]
    }

    #[test]
    fn each_value_comes_once_under_its_groups_1096() {
        let t = tracks();
        let rows = |columns: &[Tag]| -> Vec<Vec<String>> {
            let columns: Vec<_> = columns.iter().copied().map(Some).collect();
            distinct_values(&t, &columns).into_iter().collect()
        };
        assert_eq!(rows(&[Tag::Artist]), [["A"], ["b"]]);
        assert_eq!(rows(&[Tag::Genre]), [[""], ["Pop"], ["Rock"]]);
        assert_eq!(
            rows(&[Tag::Date, Tag::Artist]),
            [["", "b"], ["2000", "A"], ["2000", "b"]]
        );
        assert_eq!(
            rows(&[Tag::Genre, Tag::Date, Tag::Artist])[1],
            ["Pop", "2000", "b"]
        );
    }

    #[test]
    fn totals_count_songs_and_seconds_1096() {
        let t = tracks();
        let of = |songs, seconds| Totals { songs, seconds };
        assert_eq!(totals(&t), of(3, 30.0));
        let genres: Vec<(String, Totals)> = totals_by(&t, Some(Tag::Genre)).into_iter().collect();
        assert_eq!(
            genres,
            [
                (String::new(), of(1, 10.0)),
                ("Pop".into(), of(1, 10.0)),
                ("Rock".into(), of(2, 20.0)),
            ]
        );
    }

    #[test]
    fn numbers_sort_as_numbers_and_words_without_case_1096() {
        let t = tracks();
        let sorted = |order, descending| -> Vec<u32> {
            let mut refs: Vec<&Track> = t.iter().collect();
            sort_tracks(&mut refs, order, descending);
            refs.iter().filter_map(|t| t.track_number).collect()
        };
        assert_eq!(sorted(TrackOrder::Tag(Tag::Track), false), [2, 9, 10]);
        assert_eq!(sorted(TrackOrder::Tag(Tag::Track), true), [10, 9, 2]);
        assert_eq!(sorted(TrackOrder::Tag(Tag::Artist), false), [2, 10, 9]);
        // equals keep their order, missing comes first
        assert_eq!(sorted(TrackOrder::Tag(Tag::Date), false), [9, 10, 2]);
        assert_eq!(sorted(TrackOrder::Tag(Tag::Date), true), [10, 2, 9]);
    }
}
