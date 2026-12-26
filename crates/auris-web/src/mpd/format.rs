//! Answers in the form of MPD: songs, names of the tags, dates and status.
//! Values go as they are, a line break becomes a space.

use std::fmt::Display;
use std::io::Write;

use auris_core::{AudioFormat, PlayStatus, RepeatMode, Roots, StopAfter, Tag, Track};

use crate::AppState;

/// The name of a tag, as MPD writes it.
pub(super) fn tag_name(tag: Tag) -> &'static str {
    match tag {
        Tag::Artist => "Artist",
        Tag::AlbumArtist => "AlbumArtist",
        Tag::Album => "Album",
        Tag::Title => "Title",
        Tag::Track => "Track",
        Tag::Disc => "Disc",
        Tag::Date => "Date",
        Tag::Genre => "Genre",
        Tag::Composer => "Composer",
        Tag::Label => "Label",
        Tag::MbTrackId => "MUSICBRAINZ_TRACKID",
    }
}

/// The other tags of MPD, with the one that stands for it: MPD does so for the
/// names to sort by. The rest are known, but no song of Auris has them.
const OTHER_TAGS: [(&str, Option<Tag>); 24] = [
    ("ArtistSort", Some(Tag::Artist)),
    ("AlbumArtistSort", Some(Tag::AlbumArtist)),
    ("AlbumSort", Some(Tag::Album)),
    ("TitleSort", Some(Tag::Title)),
    ("ComposerSort", Some(Tag::Composer)),
    ("Name", None),
    ("Mood", None),
    ("OriginalDate", None),
    ("Performer", None),
    ("Conductor", None),
    ("Work", None),
    ("Movement", None),
    ("MovementNumber", None),
    ("ShowMovement", None),
    ("Ensemble", None),
    ("Location", None),
    ("Grouping", None),
    ("Comment", None),
    ("MUSICBRAINZ_ARTISTID", None),
    ("MUSICBRAINZ_ALBUMID", None),
    ("MUSICBRAINZ_ALBUMARTISTID", None),
    ("MUSICBRAINZ_RELEASETRACKID", None),
    ("MUSICBRAINZ_WORKID", None),
    ("MUSICBRAINZ_RELEASEGROUPID", None),
];

/// A tag as a client names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct NamedTag {
    pub name: &'static str,
    /// Where its values are, `None` when no song has it.
    pub tag: Option<Tag>,
}

/// `None` for a word that is no tag of MPD.
pub(super) fn tag_by_name(name: &str) -> Option<NamedTag> {
    let known = Tag::ALL.into_iter().map(|t| (tag_name(t), Some(t)));
    known
        .chain(OTHER_TAGS)
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|(name, tag)| NamedTag { name, tag })
}

/// The tags a client wants in the songs it gets: all until it says otherwise.
#[derive(Debug, Clone, Copy)]
pub(super) struct TagMask(u16);

impl Default for TagMask {
    fn default() -> Self {
        TagMask(u16::MAX)
    }
}

impl TagMask {
    pub(super) fn none() -> Self {
        TagMask(0)
    }

    pub(super) fn has(self, tag: Tag) -> bool {
        self.0 & (1 << tag as u16) != 0
    }

    pub(super) fn set(&mut self, tag: Tag, on: bool) {
        let bit = 1 << tag as u16;
        self.0 = if on { self.0 | bit } else { self.0 & !bit };
    }
}

/// The answer of a command, line by line; a picture is not text.
#[derive(Default)]
pub(super) struct Reply(pub Vec<u8>);

impl Reply {
    /// Text as it is, its line break included.
    pub(super) fn raw(&mut self, text: &str) {
        self.0.extend_from_slice(text.as_bytes());
    }

    /// Bytes, after a line that tells how many.
    pub(super) fn binary(&mut self, bytes: &[u8]) {
        self.pair("binary", bytes.len());
        self.0.extend_from_slice(bytes);
        self.raw("\n");
    }

    /// `key: value`.
    pub(super) fn pair(&mut self, key: &str, value: impl Display) {
        let _ = writeln!(self.0, "{key}: {value}");
    }

    /// A value that comes from a file or a person.
    pub(super) fn text(&mut self, key: &str, value: &str) {
        if value.contains(['\n', '\r']) {
            self.pair(key, value.replace(['\n', '\r'], " "));
        } else {
            self.pair(key, value);
        }
    }

    /// Unix seconds, in the ISO 8601 form of MPD.
    pub(super) fn date(&mut self, key: &str, secs: i64) {
        if let Some(at) = chrono::DateTime::from_timestamp(secs, 0) {
            self.pair(key, at.format("%Y-%m-%dT%H:%M:%SZ"));
        }
    }

    /// A song, without its place in the queue.
    pub(super) fn song(&mut self, t: &Track, roots: &Roots, mask: TagMask) {
        self.text("file", &roots.path(&t.uri));
        if let Some(at) = t.modified_at {
            self.date("Last-Modified", at);
        }
        self.date("Added", t.added_at);
        match t.format {
            Some(AudioFormat::Pcm {
                sample_rate,
                bits,
                channels,
                ..
            }) => self.pair("Format", format_args!("{sample_rate}:{bits}:{channels}")),
            Some(AudioFormat::Dsd {
                sample_rate,
                channels,
            }) => {
                let times = sample_rate / 44_100;
                self.pair("Format", format_args!("dsd{times}:{channels}"));
            }
            _ => {}
        }
        for tag in Tag::ALL.into_iter().filter(|&tag| mask.has(tag)) {
            for value in tag.values(t) {
                self.text(tag_name(tag), &value);
            }
        }
        if let Some(secs) = t.duration_secs {
            self.pair("Time", secs.round() as u64);
            self.pair("duration", format_args!("{secs:.3}"));
        }
    }

    /// The song of a queue entry, with its place and number.
    pub(super) fn entry(&mut self, t: &Track, pos: usize, id: u32, roots: &Roots, mask: TagMask) {
        self.song(t, roots, mask);
        self.pair("Pos", pos);
        self.pair("Id", id);
    }
}

/// The version of the queue as MPD counts it: 31 bits that grow at each edit.
pub(super) fn version(rev: u64) -> u32 {
    (rev & 0x7fff_ffff) as u32
}

pub(super) fn status(state: &AppState, out: &mut Reply) {
    let st = state.engine.state();
    out.pair("volume", st.volume);
    out.pair("repeat", u8::from(st.repeat != RepeatMode::Off));
    out.pair("random", u8::from(st.shuffle));
    out.pair(
        "single",
        match (st.repeat, st.stop_after) {
            (RepeatMode::One, _) | (_, StopAfter::Always) => "1",
            (_, StopAfter::Once) => "oneshot",
            _ => "0",
        },
    );
    out.pair("consume", 0);
    out.pair("partition", "default");
    out.pair("playlist", version(st.queue.rev()));
    out.pair("playlistlength", st.queue.len());
    out.pair("mixrampdb", 0);
    let playing = match st.status {
        PlayStatus::Playing => "play",
        PlayStatus::Paused => "pause",
        PlayStatus::Stopped => "stop",
    };
    out.pair("state", playing);
    out.pair("lastloadedplaylist", "");
    let crossfade = state
        .settings
        .read()
        .map(|s| s.playback.crossfade_secs)
        .unwrap_or(0.0);
    if crossfade > 0.0 {
        out.pair("xfade", crossfade.round() as u32);
    }
    let scans = state.library.changes().borrow().scans;
    if scans % 2 == 1 {
        out.pair("updating_db", scans.div_ceil(2));
    }
    let Some(i) = st.queue_index else {
        return;
    };
    if let Some(id) = st.queue.ids().get(i) {
        out.pair("song", i);
        out.pair("songid", id);
    }
    let (at, long) = (st.position_secs, st.duration_secs);
    out.pair("time", format_args!("{}:{}", at.round(), long.round()));
    out.pair("elapsed", format_args!("{at:.3}"));
    out.pair("duration", format_args!("{long:.3}"));
    match st.current_format {
        Some(AudioFormat::Pcm {
            sample_rate,
            bits,
            channels,
            ..
        }) => out.pair("audio", format_args!("{sample_rate}:{bits}:{channels}")),
        Some(AudioFormat::Dsd {
            sample_rate,
            channels,
        }) => out.pair(
            "audio",
            format_args!("dsd{}:{channels}", sample_rate / 44_100),
        ),
        // parameters unknown without opening (#833): no audio line
        _ => {}
    }
    if let Some(next) = state.engine.following_index()
        && let Some(id) = st.queue.ids().get(next)
    {
        out.pair("nextsong", next);
        out.pair("nextsongid", id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tag_names_are_read_back_without_case_1096() {
        for tag in Tag::ALL {
            let (name, tag) = (tag_name(tag), Some(tag));
            assert_eq!(tag_by_name(name), Some(NamedTag { name, tag }));
            assert_eq!(tag_by_name(&name.to_uppercase()).unwrap().tag, tag);
        }
        let performer = tag_by_name("performer").unwrap();
        assert_eq!((performer.name, performer.tag), ("Performer", None));
        assert_eq!(tag_by_name("foo"), None);
    }

    #[test]
    fn a_mask_keeps_each_tag_apart_1096() {
        let mut mask = TagMask::none();
        mask.set(Tag::Album, true);
        assert!(mask.has(Tag::Album) && !mask.has(Tag::Artist));
        let mut all = TagMask::default();
        all.set(Tag::Album, false);
        assert!(!all.has(Tag::Album) && all.has(Tag::MbTrackId));
    }

    #[test]
    fn values_stay_on_one_line_and_dsd_names_its_rate_1096() {
        let mut t = Track::new("http://a/x.dsf".into(), "http".into());
        t.title = "a\r\nb".into();
        t.added_at = 0;
        t.format = Some(AudioFormat::Dsd {
            sample_rate: 2_822_400,
            channels: 2,
        });
        let mut out = Reply::default();
        out.song(&t, &Roots::default(), TagMask::default());
        let out = String::from_utf8(out.0).unwrap();
        assert!(out.contains("Title: a  b\n"), "{out}");
        assert!(out.contains("Format: dsd64:2\n"), "{out}");
        assert!(out.contains("Added: 1970-01-01T00:00:00Z\n"), "{out}");
        assert_eq!(version(u64::MAX), 0x7fff_ffff);
    }
}
