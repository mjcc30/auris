//! Tags of a track by name, and conditions on them (#1096).

use std::borrow::Cow;

use crate::{Roots, Track, fold, is_under};

/// A tag that Auris knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tag {
    Artist,
    AlbumArtist,
    Album,
    Title,
    Track,
    Disc,
    Date,
    Genre,
    Composer,
    Label,
    /// MusicBrainz id of the recording.
    MbTrackId,
}

fn text(s: &str) -> Vec<Cow<'_, str>> {
    let some = Some(s).filter(|s| !s.is_empty());
    some.map(Cow::Borrowed).into_iter().collect()
}

fn number<'a>(n: Option<u32>) -> Vec<Cow<'a, str>> {
    n.map(|n| Cow::Owned(n.to_string())).into_iter().collect()
}

impl Tag {
    pub const ALL: [Tag; 11] = [
        Tag::Artist,
        Tag::AlbumArtist,
        Tag::Album,
        Tag::Title,
        Tag::Track,
        Tag::Disc,
        Tag::Date,
        Tag::Genre,
        Tag::Composer,
        Tag::Label,
        Tag::MbTrackId,
    ];

    /// Values of the tag, none when the track does not have it.
    pub fn values(self, t: &Track) -> Vec<Cow<'_, str>> {
        match self {
            Tag::Artist => text(&t.artist),
            Tag::AlbumArtist => text(&t.album_artist),
            Tag::Album => text(&t.album),
            Tag::Title => text(&t.title),
            Tag::Track => number(t.track_number),
            Tag::Disc => number(t.disc_number),
            Tag::Date => number(t.year),
            Tag::Genre => {
                let genres = t.genre.as_deref().unwrap_or_default().split(';');
                let genres = genres.map(str::trim).filter(|g| !g.is_empty());
                genres.map(Cow::Borrowed).collect()
            }
            Tag::Composer => text(t.composer.as_deref().unwrap_or_default()),
            Tag::Label => text(t.label.as_deref().unwrap_or_default()),
            Tag::MbTrackId => text(t.mb_track_id.as_deref().unwrap_or_default()),
        }
    }
}

/// What a condition looks at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Tag(Tag),
    /// Any of the tags.
    Any,
    /// The path of the file in the tree ([`Roots::path`]).
    File,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compare {
    Equals,
    Contains,
    StartsWith,
}

/// Condition on a track.
#[derive(Debug, Clone, PartialEq)]
pub enum TrackFilter {
    /// One of the values passes. A track without the tag counts as an empty
    /// value. Built by [`TrackFilter::field`].
    Field {
        field: Field,
        compare: Compare,
        value: String,
        /// Case and accents do not count; `value` is folded already.
        folded: bool,
    },
    /// In this folder of the tree ([`Roots::path`]), at any depth.
    Under(String),
    /// Entered the library at this time (Unix seconds) or after.
    AddedSince(i64),
    /// All of them; an empty list lets every track pass.
    All(Vec<TrackFilter>),
    Not(Box<TrackFilter>),
}

impl TrackFilter {
    /// `folded`: case and accents do not count.
    pub fn field(field: Field, compare: Compare, value: &str, folded: bool) -> Self {
        let value = if folded { fold(value) } else { value.into() };
        TrackFilter::Field {
            field,
            compare,
            value,
            folded,
        }
    }

    /// `roots`: the tree that paths are read in.
    pub fn matches(&self, t: &Track, roots: &Roots) -> bool {
        match self {
            TrackFilter::All(all) => all.iter().all(|f| f.matches(t, roots)),
            TrackFilter::Not(f) => !f.matches(t, roots),
            TrackFilter::Under(folder) => is_under(&roots.path(&t.uri), folder),
            TrackFilter::AddedSince(at) => t.added_at >= *at,
            TrackFilter::Field {
                field,
                compare,
                value,
                folded,
            } => {
                let one = |v: &str| {
                    let v = if *folded {
                        fold(v).into()
                    } else {
                        Cow::from(v)
                    };
                    match compare {
                        Compare::Equals => v == value.as_str(),
                        Compare::Contains => v.contains(value.as_str()),
                        Compare::StartsWith => v.starts_with(value.as_str()),
                    }
                };
                let tag = |tag: Tag| {
                    let values = tag.values(t);
                    (values.is_empty() && value.is_empty()) || values.iter().any(|v| one(v))
                };
                match field {
                    Field::Tag(t) => tag(*t),
                    Field::Any => Tag::ALL.into_iter().any(tag),
                    Field::File => one(&roots.path(&t.uri)),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track() -> Track {
        let mut t = Track::new("src://nas/Björk/Post/01 Army.flac".into(), "nas".into());
        t.title = "Army of Me".into();
        t.artist = "Björk".into();
        t.album_artist = "Björk".into();
        t.album = "Post".into();
        t.track_number = Some(1);
        t.year = Some(1995);
        t.genre = Some("Electronic; Trip Hop ;".into());
        t.added_at = 1_000;
        t
    }

    fn roots() -> Roots {
        Roots::new(&[crate::Source {
            id: "nas".into(),
            name: "NAS".into(),
            kind: crate::SourceKind::Archive,
            enabled: true,
        }])
    }

    fn is(field: Field, compare: Compare, value: &str, folded: bool) -> bool {
        TrackFilter::field(field, compare, value, folded).matches(&track(), &roots())
    }

    #[test]
    fn a_tag_gives_each_of_its_values_and_none_when_absent_1096() {
        let t = track();
        assert_eq!(Tag::Genre.values(&t), ["Electronic", "Trip Hop"]);
        assert_eq!(Tag::Track.values(&t), ["1"]);
        assert_eq!(Tag::Date.values(&t), ["1995"]);
        assert_eq!(Tag::Album.values(&t), ["Post"]);
        for tag in [Tag::Disc, Tag::Composer, Tag::Label, Tag::MbTrackId] {
            assert!(tag.values(&t).is_empty(), "{tag:?}");
        }
    }

    #[test]
    fn a_field_is_compared_as_asked_1096() {
        use Compare::*;
        let artist = Field::Tag(Tag::Artist);
        assert!(is(artist, Equals, "Björk", false));
        assert!(!is(artist, Equals, "björk", false));
        assert!(is(artist, Equals, "BJORK", true));
        assert!(!is(artist, Equals, "bjor", true));
        assert!(is(artist, Contains, "jör", false));
        assert!(!is(artist, Contains, "JÖR", false));
        assert!(is(artist, StartsWith, "bj", true));
        assert!(!is(artist, StartsWith, "ork", true));
        // each genre on its own
        assert!(is(Field::Tag(Tag::Genre), Equals, "Trip Hop", false));
        assert!(!is(
            Field::Tag(Tag::Genre),
            Equals,
            "Electronic; Trip Hop",
            false
        ));
        // absent is empty, and only that
        assert!(is(Field::Tag(Tag::Disc), Equals, "", false));
        assert!(!is(Field::Tag(Tag::Disc), Equals, "1", false));
        assert!(!is(artist, Equals, "", false));
        assert!(is(Field::Any, Contains, "trip", true));
        assert!(!is(Field::Any, Contains, "flac", true), "a path is no tag");
        assert!(is(Field::File, Contains, "01 army", true));
        assert!(is(
            Field::File,
            Equals,
            "NAS/Björk/Post/01 Army.flac",
            false
        ));
    }

    #[test]
    fn conditions_combine_1096() {
        let album = |v: &str| TrackFilter::field(Field::Tag(Tag::Album), Compare::Equals, v, false);
        let (t, roots) = (track(), roots());
        let passes = |f: TrackFilter| f.matches(&t, &roots);
        assert!(passes(TrackFilter::All(vec![])));
        assert!(!passes(TrackFilter::All(vec![
            album("Post"),
            album("Debut")
        ])));
        let not = TrackFilter::Not(Box::new(album("Debut")));
        assert!(passes(TrackFilter::All(vec![album("Post"), not])));
        assert!(passes(TrackFilter::AddedSince(1_000)));
        assert!(!passes(TrackFilter::AddedSince(1_001)));
        assert!(passes(TrackFilter::Under("NAS/Björk".into())));
        assert!(!passes(TrackFilter::Under("NAS/Bj".into())));
    }
}
