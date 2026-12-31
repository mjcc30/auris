//! Evaluation of smart playlist rules over a set of tracks (no storage).

use auris_core::{SmartField, SmartOp, SmartRule, SmartRules, SmartSort, Track};

use crate::browse::{genre_key, genre_tags};

// ---------- Smart playlists (#98) ----------

/// Track field seen as a string (case-insensitive comparisons).
fn smart_field_str(t: &Track, f: SmartField) -> Option<String> {
    match f {
        SmartField::Title => Some(t.title.clone()),
        SmartField::Artist => Some(t.artist.clone()),
        SmartField::Album => Some(t.album.clone()),
        SmartField::AlbumArtist => Some(t.album_artist.clone()),
        SmartField::Genre => t.genre.clone(),
        SmartField::Format => t.format.map(|fmt| match fmt {
            auris_core::AudioFormat::Pcm { .. } => "pcm".to_string(),
            auris_core::AudioFormat::Dsd { .. } => "dsd".to_string(),
            // codec known only (#833): the codec name itself
            auris_core::AudioFormat::CodecOnly { codec } => codec.name().to_string(),
        }),
        SmartField::Source => Some(t.source_id.clone()),
        _ => None,
    }
}

/// Track field seen as a number (numeric comparisons).
fn smart_field_num(t: &Track, f: SmartField) -> Option<f64> {
    match f {
        SmartField::Year => t.year.map(f64::from),
        SmartField::DurationSecs => t.duration_secs,
        SmartField::TrackNumber => t.track_number.map(f64::from),
        SmartField::BitDepth => match t.format {
            Some(auris_core::AudioFormat::Pcm { bits, .. }) => Some(f64::from(bits)),
            _ => None,
        },
        SmartField::SampleRate => match t.format {
            Some(auris_core::AudioFormat::Pcm { sample_rate, .. })
            | Some(auris_core::AudioFormat::Dsd { sample_rate, .. }) => {
                Some(f64::from(sample_rate))
            }
            // unknown without opening (#833)
            None | Some(auris_core::AudioFormat::CodecOnly { .. }) => None,
        },
        _ => None,
    }
}

/// Does a rule match the track?
fn smart_rule_match(r: &SmartRule, t: &Track) -> bool {
    if r.field == SmartField::HasCover {
        let v = r.value.as_bool().unwrap_or(false);
        return match r.op {
            SmartOp::Eq => t.has_cover == v,
            SmartOp::Ne => t.has_cover != v,
            _ => false,
        };
    }
    if let Some(n) = smart_field_num(t, r.field) {
        let v = r
            .value
            .as_f64()
            .or_else(|| r.value.as_str().and_then(|s| s.parse::<f64>().ok()));
        return match (v, r.op) {
            (Some(v), SmartOp::Eq) => n == v,
            (Some(v), SmartOp::Ne) => n != v,
            (Some(v), SmartOp::Gt) => n > v,
            (Some(v), SmartOp::Lt) => n < v,
            (Some(v), SmartOp::Gte) => n >= v,
            (Some(v), SmartOp::Lte) => n <= v,
            // numeric field present but non-numeric value: eq fails, ne succeeds
            (None, SmartOp::Ne) => true,
            _ => false,
        };
    }
    let sl = smart_field_str(t, r.field)
        .map(|s| s.to_lowercase())
        .unwrap_or_default();
    let v = r
        .value
        .as_str()
        .map(|s| s.to_lowercase())
        .unwrap_or_default();
    // equal, not equal and contains look at each genre of the tag, as the genre
    // cards do (#1028); no genre counts as an empty one
    let mut values = match r.field {
        SmartField::Genre => genre_tags(t).iter().map(|g| genre_key(g)).collect(),
        _ => vec![sl.clone()],
    };
    if values.is_empty() {
        values.push(String::new());
    }
    match r.op {
        SmartOp::Eq => values.contains(&v),
        SmartOp::Ne => !values.contains(&v),
        SmartOp::Contains => !v.is_empty() && values.iter().any(|s| s.contains(&v)),
        SmartOp::Gt => sl > v,
        SmartOp::Lt => sl < v,
        SmartOp::Gte => sl >= v,
        SmartOp::Lte => sl <= v,
    }
}

/// Evaluates rules (#98) over a set of tracks: filter (AND/OR), sort, limit.
pub fn eval_smart_tracks(tracks: Vec<Track>, rules: &SmartRules) -> Vec<Track> {
    let mut out: Vec<Track> = tracks
        .into_iter()
        .filter(|t| smart_match(rules, t))
        .collect();
    if let Some(s) = &rules.sort {
        smart_sort(&mut out, s);
    }
    if let Some(l) = rules.limit {
        out.truncate(l);
    }
    out
}

fn smart_match(rules: &SmartRules, t: &Track) -> bool {
    if rules.rules.is_empty() {
        return true;
    }
    if rules.match_all {
        rules.rules.iter().all(|r| smart_rule_match(r, t))
    } else {
        rules.rules.iter().any(|r| smart_rule_match(r, t))
    }
}

/// Heterogeneous sort key: bool < number < string.
#[derive(Debug, PartialEq, PartialOrd)]
enum SmartKey {
    B(bool),
    N(f64),
    S(String),
}

fn smart_key(t: &Track, f: SmartField) -> SmartKey {
    if f == SmartField::HasCover {
        return SmartKey::B(t.has_cover);
    }
    match smart_field_num(t, f) {
        Some(n) => SmartKey::N(n),
        None => SmartKey::S(
            smart_field_str(t, f)
                .map(|s| s.to_lowercase())
                .unwrap_or_default(),
        ),
    }
}

fn smart_sort(out: &mut [Track], s: &SmartSort) {
    out.sort_by(|a, b| {
        let ord = smart_key(a, s.field)
            .partial_cmp(&smart_key(b, s.field))
            .unwrap_or(std::cmp::Ordering::Equal);
        if s.desc { ord.reverse() } else { ord }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_track(
        title: &str,
        artist: &str,
        genre: Option<&str>,
        year: Option<u32>,
        secs: f64,
    ) -> Track {
        let mut t = Track::new(format!("src://s/{title}.flac"), "s".into());
        t.title = title.into();
        t.artist = artist.into();
        t.genre = genre.map(str::to_string);
        t.year = year;
        t.duration_secs = Some(secs);
        t
    }

    fn rule(field: SmartField, op: SmartOp, value: serde_json::Value) -> SmartRule {
        SmartRule { field, op, value }
    }

    #[test]
    fn smart_playlist_filtre_et_tri() {
        let tracks = vec![
            mk_track("A", "X", Some("Jazz"), Some(1975), 200.0),
            mk_track("B", "Y", Some("Rock"), Some(1990), 300.0),
            mk_track("C", "X", Some("Jazz"), Some(1985), 100.0),
        ];
        // genre=Jazz AND year>1980, sort year desc, limit 10
        let rules = SmartRules {
            match_all: true,
            rules: vec![
                rule(SmartField::Genre, SmartOp::Eq, "jazz".into()),
                rule(SmartField::Year, SmartOp::Gt, 1980.into()),
            ],
            sort: Some(SmartSort {
                field: SmartField::Year,
                desc: true,
            }),
            limit: Some(10),
        };
        let out = eval_smart_tracks(tracks.clone(), &rules);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].title, "C");
        // OR: Jazz or Rock -> 3, sort duration asc
        let rules = SmartRules {
            match_all: false,
            rules: vec![
                rule(SmartField::Genre, SmartOp::Eq, "jazz".into()),
                rule(SmartField::Genre, SmartOp::Eq, "rock".into()),
            ],
            sort: Some(SmartSort {
                field: SmartField::DurationSecs,
                desc: false,
            }),
            limit: None,
        };
        let out = eval_smart_tracks(tracks.clone(), &rules);
        assert_eq!(
            out.iter().map(|t| t.title.as_str()).collect::<Vec<_>>(),
            ["C", "A", "B"]
        );
        // limit
        let mut rules = rules.clone();
        rules.limit = Some(2);
        let out = eval_smart_tracks(tracks, &rules);
        assert_eq!(out.len(), 2);
    }

    #[test]
    fn smart_playlist_contains_et_champ_absent() {
        let tracks = vec![
            mk_track("The Best Of", "X", None, None, 10.0),
            mk_track("Other", "Y", None, None, 20.0),
        ];
        // title contains "best" (case-insensitive)
        let rules = SmartRules {
            match_all: true,
            rules: vec![rule(SmartField::Title, SmartOp::Contains, "BEST".into())],
            sort: None,
            limit: None,
        };
        let out = eval_smart_tracks(tracks.clone(), &rules);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].title, "The Best Of");
        // genre missing: eq "" matches tracks without genre, ne "" does not
        let rules = SmartRules {
            match_all: true,
            rules: vec![rule(SmartField::Genre, SmartOp::Ne, "jazz".into())],
            sort: None,
            limit: None,
        };
        assert_eq!(eval_smart_tracks(tracks.clone(), &rules).len(), 2);
    }

    #[test]
    fn a_genre_rule_reads_each_genre_of_a_tag_1028() {
        let genres = [
            ("A", Some("Rock; Jazz")),
            ("B", Some("Jazz")),
            ("C", Some("Rock")),
            ("D", Some("Acid Jazz;Électro")),
            ("E", None),
        ];
        let tracks: Vec<Track> = genres
            .map(|(title, genre)| mk_track(title, "X", genre, None, 1.0))
            .into();
        let titles = |op, value: &str| {
            let rules = SmartRules {
                match_all: true,
                rules: vec![rule(SmartField::Genre, op, value.into())],
                sort: None,
                limit: None,
            };
            let found = eval_smart_tracks(tracks.clone(), &rules);
            found.into_iter().map(|t| t.title).collect::<String>()
        };
        assert_eq!(titles(SmartOp::Eq, "jazz"), "AB");
        assert_eq!(titles(SmartOp::Eq, "ÉLECTRO"), "D");
        // none of its genres
        assert_eq!(titles(SmartOp::Ne, "Jazz"), "CDE");
        assert_eq!(titles(SmartOp::Contains, "jazz"), "ABD");
        // never across two genres
        assert_eq!(titles(SmartOp::Contains, "k; j"), "");
        // no genre is an empty one
        assert_eq!(titles(SmartOp::Eq, ""), "E");
        assert_eq!(titles(SmartOp::Ne, ""), "ABCD");
    }
}
