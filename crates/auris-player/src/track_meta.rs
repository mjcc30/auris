//! Track built from what the decoder read (tags, duration).

use auris_core::Track;

use crate::decoder::TrackMeta;

pub(crate) fn track_from_uri(uri: &str, meta: &TrackMeta, duration: Option<f64>) -> Track {
    let source_id = auris_sources::parse_src_uri(uri)
        .map(|(id, _)| id)
        .unwrap_or_else(|| "http".to_string());
    let mut t = Track::new(uri.to_string(), source_id);
    if let Some(v) = &meta.title {
        t.title = v.clone();
    }
    if let Some(v) = &meta.artist {
        t.artist = v.clone();
    }
    if let Some(v) = &meta.album {
        t.album = v.clone();
    }
    if let Some(v) = &meta.album_artist {
        t.album_artist = v.clone();
    } else {
        t.album_artist = t.artist.clone();
    }
    t.track_number = meta.track_number;
    t.disc_number = meta.disc_number;
    t.year = meta.year;
    t.genre = meta.genre.clone();
    t.duration_secs = duration.or(meta.duration_secs);
    t.format = meta.format;
    t.has_cover = meta.has_cover;
    t.composer = meta.composer.clone();
    t.producer = meta.producer.clone();
    t.label = meta.label.clone();
    t.publisher = meta.publisher.clone();
    t.isrc = meta.isrc.clone();
    t.copyright = meta.copyright.clone();
    t.lyrics = meta.lyrics.clone();
    t.mb_track_id = meta.mb_track_id.clone();
    t.replay_gain = meta.replay_gain;
    t.finalize_keys();
    t
}
