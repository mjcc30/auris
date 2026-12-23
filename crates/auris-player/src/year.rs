//! The year of a date tag (#1007).

use std::collections::HashMap;

/// Finds the year in a date tag, wherever it is: `2019`,
/// `2019-05-24[Thh:mm:ss]`, `24-05-2019` (or with `/`, `.`), `2019-2021` (the
/// first one). `20190524` is read too: it is the ISO 8601 basic form, but only
/// with a real month and day, so that another long number is not taken for a
/// date. `None` without a four-digit year: nothing is guessed.
///
/// Only release date tags are given to it: original dates (`ORIGINALDATE`,
/// `TDOR`...) are not read, the year of an album is the one of the release.
pub(crate) fn year_of(date: &str) -> Option<u32> {
    date.split(|c: char| !c.is_ascii_digit())
        .find_map(|digits| {
            let n: u32 = digits.parse().ok()?;
            let year = match digits.len() {
                4 => n,
                8 if (1..=12).contains(&(n / 100 % 100)) && (1..=31).contains(&(n % 100)) => {
                    n / 10_000
                }
                _ => return None,
            };
            (year > 0).then_some(year)
        })
}

/// Year of the first of `keys` whose tag holds one.
pub(crate) fn year_in(tags: &HashMap<String, String>, keys: &[&str]) -> Option<u32> {
    keys.iter().find_map(|k| year_of(tags.get(*k)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decoder::{TrackMeta, apply_raw_tag};

    #[test]
    fn year_is_found_wherever_it_is() {
        for date in [
            "2019",
            "2019-05",
            "2019-05-24",
            "2019-05-24T10:15:30",
            "2019-05-24T07:00:00Z",
            "24-05-2019",
            "24/05/2019",
            "24.05.2019",
            " 24-05-2019 ",
            "2019-2021",
            "20190524",
        ] {
            assert_eq!(year_of(date), Some(2019), "{date}");
        }
    }

    #[test]
    fn nothing_is_guessed() {
        for date in [
            "",
            "24-05-19",
            "19",
            "0000",
            "0000-00-00",
            "unknown",
            "201",
            "12019",
            "201905",
            "20191340",
            "20190500",
            "24052019",
            "05242019",
        ] {
            assert_eq!(year_of(date), None, "{date}");
        }
    }

    #[test]
    fn a_bad_date_never_erases_a_year_already_read() {
        let mut m = TrackMeta::default();
        apply_raw_tag(&mut m, "YEAR", "2019");
        apply_raw_tag(&mut m, "DATE", "24-05-19");
        assert_eq!(m.year, Some(2019));
    }

    #[test]
    fn original_dates_stay_ignored() {
        let mut m = TrackMeta::default();
        apply_raw_tag(&mut m, "DATE", "24-05-2019");
        for key in ["ORIGINALDATE", "ORIGINALYEAR", "TDOR", "TORY"] {
            apply_raw_tag(&mut m, key, "1971");
        }
        assert_eq!(m.year, Some(2019));
    }

    #[test]
    fn mp4_day_atom_is_a_date() {
        let mut m = TrackMeta::default();
        // the raw key as `read_metadata` upper-cases it
        apply_raw_tag(&mut m, "\u{a9}DAY", "2019");
        assert_eq!(m.year, Some(2019));
    }

    #[test]
    fn ffprobe_tags_give_the_first_readable_year() {
        let tags = |pairs: &[(&str, &str)]| -> HashMap<String, String> {
            pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect()
        };
        let keys = ["date", "year", "wm/year"];
        for (pairs, year) in [
            (&[("date", "24-05-2019")][..], Some(2019)),
            (&[("date", "24-05-19"), ("year", "2019")][..], Some(2019)),
            (&[("date", ""), ("wm/year", "2019")][..], Some(2019)),
            (&[("date", "2019"), ("year", "1971")][..], Some(2019)),
            (&[("originaldate", "1971")][..], None),
        ] {
            assert_eq!(year_in(&tags(pairs), &keys), year, "{pairs:?}");
        }
    }
}
