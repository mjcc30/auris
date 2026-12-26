//! Tracks and their audio format.

use crate::{BrowseEntry, ReplayGain};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Recognized audio file extensions (PCM + DSD).
pub const AUDIO_EXTENSIONS: &[&str] = &[
    "flac", "wav", "aif", "aiff", "alac", "m4a", "mp4", "mp3", "aac", "ogg", "opus", "oga",
    "vorbis", "wma", "wv", "caf", "dsf", "dff", "iso", "ape", "mpc", "tta", "tak",
];

pub fn is_audio_file(path: &str) -> bool {
    path.rsplit('.')
        .next()
        .map(|e| {
            let e = e.to_ascii_lowercase();
            AUDIO_EXTENSIONS.contains(&e.as_str())
        })
        .unwrap_or(false)
}

/// Container/codec of a PCM stream, shown as « FLAC · 24 bits / 96 kHz » (#727).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Codec {
    Flac,
    Mp3,
    Aac,
    Alac,
    Wav,
    Aiff,
    Ogg,
    Opus,
    Wma,
    Ape,
    Wv,
    /// Codec this version does not know (written by a newer index).
    #[serde(other)]
    Other,
}

impl Codec {
    /// Codec from a file extension (case-insensitive); `None` when unknown.
    pub fn from_extension(ext: &str) -> Option<Self> {
        Some(match ext.to_ascii_lowercase().as_str() {
            "flac" => Self::Flac,
            "mp3" => Self::Mp3,
            "aac" => Self::Aac,
            "alac" => Self::Alac,
            "wav" => Self::Wav,
            "aif" | "aiff" => Self::Aiff,
            "ogg" | "oga" | "vorbis" => Self::Ogg,
            "opus" => Self::Opus,
            "wma" => Self::Wma,
            "ape" => Self::Ape,
            "wv" => Self::Wv,
            // m4a/mp4 may hold AAC or ALAC: left to the decoder, not guessed.
            _ => return None,
        })
    }

    /// Lowercase name, as shown in badges (« flac », « mp3 »).
    pub fn name(self) -> &'static str {
        match self {
            Self::Flac => "flac",
            Self::Mp3 => "mp3",
            Self::Aac => "aac",
            Self::Alac => "alac",
            Self::Wav => "wav",
            Self::Aiff => "aiff",
            Self::Ogg => "ogg",
            Self::Opus => "opus",
            Self::Wma => "wma",
            Self::Ape => "ape",
            Self::Wv => "wv",
            Self::Other => "other",
        }
    }
}

/// Audio format of a track.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum AudioFormat {
    /// PCM (FLAC, WAV, ALAC, MP3...): sample_rate in Hz, bit depth in bits.
    Pcm {
        sample_rate: u32,
        bits: u8,
        channels: u8,
        /// Absent from older indexes and when unknown, hence `default`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        codec: Option<Codec>,
    },
    /// DSD (DSF/DFF): dsd64/128/256 -> DSD sample_rate in Hz (44100*64*n).
    Dsd { sample_rate: u32, channels: u8 },
    /// Codec of a stream whose parameters (rate, depth, channels) are not
    /// known without opening it — a Deezer 30 s MP3 excerpt, an archive.org
    /// file judged by its extension (#833). No parameter is invented (#780).
    #[serde(rename = "codec")]
    CodecOnly { codec: Codec },
}

impl AudioFormat {
    pub fn dsd_multiplier(sample_rate: u32) -> Option<u8> {
        let base = 44100u32;
        if !sample_rate.is_multiple_of(base) {
            return None;
        }
        match sample_rate / base {
            64 => Some(1),
            128 => Some(2),
            256 => Some(4),
            512 => Some(8),
            _ => None,
        }
    }

    pub fn label(&self) -> String {
        match self {
            AudioFormat::Pcm {
                sample_rate,
                bits,
                channels,
                ..
            } => {
                format!(
                    "{} bit / {} kHz / {} ch",
                    bits,
                    sample_rate / 1000,
                    channels
                )
            }
            AudioFormat::Dsd {
                sample_rate,
                channels,
            } => {
                let mult = Self::dsd_multiplier(*sample_rate).unwrap_or(0);
                format!("DSD{} / {} ch", 64 * mult as u32, channels)
            }
            AudioFormat::CodecOnly { codec } => codec.name().to_string(),
        }
    }
}

/// A track in the library.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Track {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub duration_secs: Option<f64>,
    pub track_number: Option<u32>,
    pub disc_number: Option<u32>,
    pub year: Option<u32>,
    pub genre: Option<String>,
    /// Playback URI: `src://<source_id>/<path>` or a direct http(s) URL.
    pub uri: String,
    pub source_id: String,
    pub format: Option<AudioFormat>,
    pub size_bytes: Option<u64>,
    /// Album key (title + album artist), for grouping.
    pub album_key: String,
    pub artist_key: String,
    pub has_cover: bool,
    /// Extended credits read at scan time (#73) — absent from older indexes, hence `default`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub composer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub producer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publisher: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub isrc: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copyright: Option<String>,
    /// Embedded lyrics (USLT/LYRICS) — stripped from the `/api/library/tracks` list
    /// to lighten the response, present on `/api/library/tracks/{id}` and `/api/infos/{id}`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lyrics: Option<String>,
    /// MusicBrainz Recording ID (tag MUSICBRAINZ_TRACKID / TXXX) — for
    /// Last.fm scrobbling (mbid) and the MusicBrainz page (#26).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mb_track_id: Option<String>,
    /// Track detected as AI-generated (#122): heuristic on the title
    /// at scan time (cloud sources may also expose an explicit flag).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ai_flag: Option<bool>,
    /// Page of the track on its streaming service (#714).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_url: Option<String>,
    /// Remote cover art carried by the track itself (#870): read from the
    /// public open.spotify.com embed page for `spotify:` tracks. Absent for
    /// library files, whose art is embedded or served by the library.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replay_gain: Option<ReplayGain>,
    pub added_at: i64,
    /// Date of the file, when the scan could read it (#1096).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modified_at: Option<i64>,
}

/// "AI upload" heuristic on the title (#122): explicit markers
/// ("(AI)", "AI generated", the French "genere par IA" label…), deliberately
/// conservative to limit false positives.
pub fn detect_ai_title(title: &str) -> bool {
    let t = title.to_lowercase();
    const MARKS: &[&str] = &[
        "(ai)",
        "[ai]",
        "{ai}",
        "ai generated",
        "ai-generated",
        "generated by ai",
        "généré par ia",
        "générée par ia",
        "fait par ia",
        "composé par ia",
        "ai cover",
        "ai remix",
        "ai music",
        "ai song",
        "ai voix",
    ];
    MARKS.iter().any(|m| t.contains(m))
}

impl Track {
    pub fn new(uri: String, source_id: String) -> Self {
        let id = Uuid::new_v4().to_string();
        let now = chrono::Utc::now().timestamp();
        let file_name = uri.rsplit('/').next().unwrap_or("").to_string();
        Track {
            id,
            title: file_name,
            artist: "Artiste inconnu".into(),
            album: "Album inconnu".into(),
            album_artist: "Artiste inconnu".into(),
            duration_secs: None,
            track_number: None,
            disc_number: None,
            year: None,
            genre: None,
            uri,
            source_id,
            format: None,
            size_bytes: None,
            album_key: String::new(),
            artist_key: String::new(),
            has_cover: false,
            composer: None,
            producer: None,
            label: None,
            publisher: None,
            isrc: None,
            copyright: None,
            lyrics: None,
            mb_track_id: None,
            ai_flag: None,
            external_url: None,
            cover_url: None,
            replay_gain: None,
            added_at: now,
            modified_at: None,
        }
    }

    /// Playable track for a browse entry: the source's tags when it has
    /// some, otherwise the display name as title.
    pub fn from_entry(e: BrowseEntry, source_id: String) -> Self {
        let mut t = Track::new(e.uri, source_id);
        t.size_bytes = e.size;
        t.format = e.format;
        match e.meta {
            Some(m) => {
                t.title = if m.title.is_empty() { e.name } else { m.title };
                if !m.artist.is_empty() {
                    t.artist = m.artist.clone();
                    t.album_artist = m.artist;
                }
                if !m.album.is_empty() {
                    t.album = m.album;
                }
                t.duration_secs = m.duration_secs;
                t.track_number = m.track_number;
                t.year = m.year;
                t.external_url = m.external_url;
            }
            None => t.title = e.name,
        }
        t.finalize_keys();
        t
    }

    pub fn finalize_keys(&mut self) {
        self.album_key = Self::album_key_for(&self.album_artist, &self.album);
        self.artist_key = self.album_artist.to_lowercase();
    }

    /// Grouping key of an album: `album_artist|normalized album title`.
    pub fn album_key_for(album_artist: &str, album: &str) -> String {
        format!(
            "{}|{}",
            album_artist.to_lowercase(),
            normalize_album_title(album)
        )
    }
}

/// Normalizes an album title for the grouping key. Multi-disc releases often
/// tag each disc with a suffix ("…, Disc 2", "(CD 1)", "Vol. 2") which would
/// otherwise split a single album into several library entries (#559).
pub fn normalize_album_title(title: &str) -> String {
    let s = title.to_lowercase();
    // Brackets carry no meaning in a key: "(Deluxe Edition)" == "[Deluxe Edition]".
    let s = s.replace(['(', ')', '[', ']', '{', '}', '<', '>'], " ");
    let s = s.replace(['’', '‘'], "'");
    let mut s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    // Strip trailing disc markers ("disc 2", "cd 1/2", "vol. 3", "side a"…),
    // but never empty a title made only of a marker.
    loop {
        let trimmed = s
            .trim_end_matches([',', '-', '–', '—', ':', ' '])
            .to_string();
        let words: Vec<&str> = trimmed.split_whitespace().collect();
        let strip = words.len() >= 3 && {
            let marker = words[words.len() - 2].trim_end_matches(['.', ',', ':']);
            let last = words[words.len() - 1];
            let num = last.chars().any(|c| c.is_ascii_digit())
                && last.chars().all(|c| c.is_ascii_digit() || c == '/');
            let letter = last.chars().count() == 1 && last.chars().all(|c| c.is_ascii_alphabetic());
            matches!(marker, "disc" | "disk" | "cd" | "vol" | "volume" | "side") && (num || letter)
        };
        if strip {
            s = words[..words.len() - 2].join(" ");
        } else {
            s = trimmed;
            break;
        }
    }
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::EntryMeta;

    fn entry(meta: Option<EntryMeta>) -> BrowseEntry {
        BrowseEntry {
            name: "3. Miles Davis — So What (09:05)".into(),
            uri: "src://q1/track/11".into(),
            is_dir: false,
            size: Some(7),
            format: Some(AudioFormat::Pcm {
                sample_rate: 96000,
                bits: 24,
                channels: 2,
                codec: None,
            }),
            is_audio: true,
            meta,
        }
    }

    #[test]
    fn codec_is_serialized_only_when_known_727() {
        let with = AudioFormat::Pcm {
            sample_rate: 96000,
            bits: 24,
            channels: 2,
            codec: Some(Codec::Flac),
        };
        let json = serde_json::to_string(&with).unwrap();
        assert!(json.contains(r#""codec":"flac""#), "{json}");
        assert_eq!(serde_json::from_str::<AudioFormat>(&json).unwrap(), with);

        let without = AudioFormat::Pcm {
            sample_rate: 44100,
            bits: 16,
            channels: 2,
            codec: None,
        };
        assert!(!serde_json::to_string(&without).unwrap().contains("codec"));
    }

    #[test]
    fn old_index_json_without_codec_still_loads_727() {
        let old = r#"{"kind":"pcm","sample_rate":44100,"bits":16,"channels":2}"#;
        assert!(matches!(
            serde_json::from_str::<AudioFormat>(old).unwrap(),
            AudioFormat::Pcm { codec: None, .. }
        ));
        let newer = r#"{"kind":"pcm","sample_rate":44100,"bits":16,"channels":2,"codec":"xyz"}"#;
        assert!(matches!(
            serde_json::from_str::<AudioFormat>(newer).unwrap(),
            AudioFormat::Pcm {
                codec: Some(Codec::Other),
                ..
            }
        ));
    }

    #[test]
    fn codec_from_extension_727() {
        // Every arm, so deleting one is caught by mutation testing (#258).
        for (ext, codec) in [
            ("FLAC", Codec::Flac),
            ("mp3", Codec::Mp3),
            ("aac", Codec::Aac),
            ("alac", Codec::Alac),
            ("wav", Codec::Wav),
            ("aif", Codec::Aiff),
            ("aiff", Codec::Aiff),
            ("ogg", Codec::Ogg),
            ("oga", Codec::Ogg),
            ("vorbis", Codec::Ogg),
            ("opus", Codec::Opus),
            ("wma", Codec::Wma),
            ("ape", Codec::Ape),
            ("wv", Codec::Wv),
        ] {
            assert_eq!(Codec::from_extension(ext), Some(codec), "{ext}");
        }
        assert_eq!(Codec::from_extension("m4a"), None);
        assert_eq!(Codec::from_extension("dsf"), None);
    }

    #[test]
    fn from_entry_keeps_source_tags_714() {
        let t = Track::from_entry(
            entry(Some(EntryMeta {
                title: "So What".into(),
                artist: "Miles Davis".into(),
                album: "Kind of Blue".into(),
                duration_secs: Some(545.0),
                track_number: Some(3),
                year: Some(1959),
                external_url: Some("https://open.qobuz.com/track/11".into()),
            })),
            "q1".into(),
        );
        assert_eq!(t.title, "So What");
        assert_eq!(t.artist, "Miles Davis");
        assert_eq!(t.album_artist, "Miles Davis");
        assert_eq!(t.album, "Kind of Blue");
        assert_eq!(t.duration_secs, Some(545.0));
        assert_eq!(t.track_number, Some(3));
        assert_eq!(t.year, Some(1959));
        assert_eq!(
            t.external_url.as_deref(),
            Some("https://open.qobuz.com/track/11")
        );
        assert_eq!(t.source_id, "q1");
        assert_eq!(t.size_bytes, Some(7));
        assert!(matches!(
            t.format,
            Some(AudioFormat::Pcm {
                sample_rate: 96000,
                ..
            })
        ));
        assert_eq!(t.album_key, "miles davis|kind of blue");
    }

    #[test]
    fn from_entry_without_tags_uses_the_display_name() {
        let t = Track::from_entry(entry(None), "q1".into());
        assert_eq!(t.title, "3. Miles Davis — So What (09:05)");
        assert_eq!(t.artist, "Artiste inconnu");
        assert!(t.external_url.is_none());
        let empty = Track::from_entry(entry(Some(EntryMeta::default())), "q1".into());
        assert_eq!(empty.title, "3. Miles Davis — So What (09:05)");
        assert_eq!(empty.album, "Album inconnu");
    }

    #[test]
    fn cover_url_round_trips_and_old_json_still_loads_870() {
        let mut t = Track::new("spotify:track:x".into(), "spotify".into());
        t.cover_url = Some("https://img/640".into());
        let json = serde_json::to_string(&t).unwrap();
        assert!(json.contains(r#""cover_url":"https://img/640""#), "{json}");
        let back: Track = serde_json::from_str(&json).unwrap();
        assert_eq!(back.cover_url.as_deref(), Some("https://img/640"));
        // a track without a remote cover keeps the payload unchanged, and an
        // index written before #870 (no cover_url key) still loads
        let plain = Track::new("src://l/a.flac".into(), "l".into());
        let old = serde_json::to_string(&plain).unwrap();
        assert!(!old.contains("cover_url"), "{old}");
        let back: Track = serde_json::from_str(&old).unwrap();
        assert_eq!(back.cover_url, None);
    }
}
