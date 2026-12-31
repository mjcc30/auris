//! Qobuz JSON -> browse entries (folders, tracks, covers, formats).

use auris_core::{AudioFormat, BrowseEntry, Codec, EntryMeta};
use serde_json::Value;

use crate::make_uri;

pub(super) fn get_str(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(|x| {
        x.as_str()
            .map(|s| s.to_string())
            .or_else(|| x.as_i64().map(|n| n.to_string()))
    })
}

pub(super) fn get_u64(v: &Value, key: &str) -> Option<u64> {
    v.get(key).and_then(|x| x.as_u64())
}

pub(super) fn get_f64(v: &Value, key: &str) -> Option<f64> {
    v.get(key).and_then(|x| x.as_f64())
}

// ---------- navigation helpers (pure, testable) ----------

pub(super) fn dir(src_id: &str, rel: &str, name: &str) -> BrowseEntry {
    BrowseEntry {
        name: name.to_string(),
        uri: make_uri(src_id, rel),
        is_dir: true,
        size: None,
        format: None,
        is_audio: false,
        meta: None,
    }
}

pub(super) fn track_entry(
    src_id: &str,
    track_id: &str,
    name: &str,
    format: Option<AudioFormat>,
    meta: EntryMeta,
) -> BrowseEntry {
    BrowseEntry {
        name: name.to_string(),
        uri: make_uri(src_id, &format!("track/{track_id}")),
        is_dir: false,
        size: None,
        format,
        is_audio: true,
        meta: Some(meta),
    }
}

/// Tags of a track (#714); `album` is the parent of an album listing,
/// whose tracks do not repeat it.
pub(super) fn track_meta(t: &Value, album: Option<&Value>) -> EntryMeta {
    let album = t.get("album").or(album);
    let title = get_str(t, "title").unwrap_or_default();
    let title = match get_str(t, "version").filter(|v| !v.is_empty()) {
        Some(v) => format!("{title} ({v})"),
        None => title,
    };
    let artist = Some(artist_name_of(t))
        .filter(|a| !a.is_empty())
        .or_else(|| album.map(artist_name_of))
        .unwrap_or_default();
    EntryMeta {
        title,
        artist,
        album: album.and_then(|a| get_str(a, "title")).unwrap_or_default(),
        duration_secs: get_f64(t, "duration").filter(|d| *d > 0.0),
        track_number: get_u64(t, "track_number").map(|n| n as u32),
        year: None,
        external_url: get_str(t, "id").map(|id| format!("https://open.qobuz.com/track/{id}")),
    }
}

/// Qobuz gives sampling rates in kHz (`96.0`, `44.1`); accept Hz too.
pub(crate) fn rate_hz(sr: f64) -> u32 {
    if sr < 1000.0 {
        (sr * 1000.0).round() as u32
    } else {
        sr as u32
    }
}

pub(super) fn album_dir(src_id: &str, album: &Value) -> BrowseEntry {
    let id = get_str(album, "id").unwrap_or_default();
    let title = get_str(album, "title").unwrap_or_else(|| "Album".into());
    let title = match get_str(album, "version").filter(|v| !v.is_empty()) {
        Some(v) => format!("{title} ({v})"),
        None => title,
    };
    let artist = artist_name_of(album);
    cache_cover("album", &id, image_of(album));
    let name = if artist.is_empty() {
        title
    } else {
        format!("{title} — {artist}")
    };
    BrowseEntry {
        name,
        uri: make_uri(src_id, &format!("album/{id}")),
        is_dir: true,
        size: None,
        format: None,
        is_audio: false,
        meta: None,
    }
}

pub(super) fn artist_dir(src_id: &str, artist: &Value) -> BrowseEntry {
    let id = get_str(artist, "id").unwrap_or_default();
    let name = get_str(artist, "name").unwrap_or_else(|| "Artiste".into());
    cache_cover("artist", &id, image_of(artist));
    BrowseEntry {
        name,
        uri: make_uri(src_id, &format!("artist/{id}")),
        is_dir: true,
        size: None,
        format: None,
        is_audio: false,
        meta: None,
    }
}

/// Tracks of an album (/album/get response with extra=tracks).
pub(super) fn album_tracks(src_id: &str, album: &Value) -> Vec<BrowseEntry> {
    // Same maximum_* fields on the album; none when it lacks them (#580).
    let fmt = track_format(album);
    album
        .get("tracks")
        .and_then(|t| t.get("items"))
        .and_then(|i| i.as_array())
        .map(|tracks| {
            tracks
                .iter()
                .filter_map(|t| {
                    let id = get_str(t, "id")?;
                    let title = get_str(t, "title").unwrap_or_else(|| "Piste".into());
                    let artist = artist_name_of(t);
                    let dur = get_f64(t, "duration").unwrap_or(0.0);
                    let name = format!(
                        "{}. {} — {} ({:02}:{:02})",
                        get_u64(t, "track_number").unwrap_or(0),
                        artist,
                        title,
                        (dur / 60.0) as u32,
                        (dur % 60.0) as u32
                    );
                    let meta = track_meta(t, Some(album));
                    Some(track_entry(
                        src_id,
                        &id,
                        &name,
                        track_format(t).or(fmt),
                        meta,
                    ))
                })
                .collect()
        })
        .unwrap_or_default()
}

pub(super) fn track_name(t: &Value) -> String {
    format!(
        "{} — {}",
        artist_name_of(t),
        get_str(t, "title").unwrap_or_default()
    )
}

// ---------- web-player parity helpers (#510, pure + testable) ----------

/// Items of a listing response: nested `<container>.items`
/// (`album/getFeatured` -> `albums.items`) or top-level `items`
/// (web-player `discover/*`, `favorite/getNewReleases`, `award/explore`).
pub(super) fn items_of<'a>(body: &'a Value, container: &str) -> Vec<&'a Value> {
    body.get(container)
        .and_then(|c| c.get("items"))
        .and_then(|i| i.as_array())
        .or_else(|| body.get("items").and_then(|i| i.as_array()))
        .map(|a| a.iter().collect())
        .unwrap_or_default()
}

/// Best artist name of an item: `artist.name`, else `artists[0].name`
/// (discover/* shape), else `performer.name` (playlist tracks).
pub(super) fn artist_name_of(v: &Value) -> String {
    v.get("artist")
        .and_then(|a| get_str(a, "name"))
        .or_else(|| {
            v.get("artists")
                .and_then(|a| a.as_array())
                .and_then(|arr| arr.first())
                .and_then(|a| get_str(a, "name"))
        })
        .or_else(|| v.get("performer").and_then(|p| get_str(p, "name")))
        .unwrap_or_default()
}

/// Cover image URL of an item: string `image` field (story, label page) or
/// `image.{large,mega,rectangle,thumbnail,small}` object, else `picture`.
pub(super) fn image_of(v: &Value) -> Option<String> {
    if let Some(s) = get_str(v, "image").filter(|s| s.starts_with("http")) {
        return Some(s);
    }
    if let Some(img) = v.get("image") {
        for key in [
            "large",
            "mega",
            "extralarge",
            "rectangle",
            "thumbnail",
            "small",
        ] {
            if let Some(s) = get_str(img, key).filter(|s| !s.is_empty()) {
                return Some(s);
            }
        }
    }
    get_str(v, "picture").filter(|s| !s.is_empty())
}

/// Cover of a playlist item: `images300[0]`, else `image.covers[0]`,
/// else the generic `image_of` (image.rectangle...).
pub(super) fn playlist_image_of(p: &Value) -> Option<String> {
    if let Some(u) = p
        .get("images300")
        .and_then(|a| a.as_array())
        .and_then(|a| a.first())
        .and_then(|x| x.as_str())
        .filter(|s| !s.is_empty())
    {
        return Some(u.to_string());
    }
    if let Some(u) = p
        .get("image")
        .and_then(|i| i.get("covers"))
        .and_then(|c| c.as_array())
        .and_then(|a| a.first())
        .and_then(|x| x.as_str())
        .filter(|s| !s.is_empty())
    {
        return Some(u.to_string());
    }
    image_of(p)
}

/// Disk-cache a cover URL discovered during a listing, so the per-card
/// `cover_url` calls (#246) do not trigger one API call per entry.
pub(super) fn cache_cover(kind: &str, id: &str, url: Option<String>) {
    if let Some(u) = url.filter(|s| !s.is_empty()) {
        crate::cache::put("qobuz", &format!("cover-{kind}-{id}"), &u);
    }
}

/// Cached cover URL (24 h TTL), if a listing already provided it.
pub(super) fn cached_cover(kind: &str, id: &str) -> Option<String> {
    crate::cache::get(
        "qobuz",
        &format!("cover-{kind}-{id}"),
        std::time::Duration::from_secs(24 * 3600),
    )
    .filter(|s| !s.is_empty())
}

pub(super) fn playlist_dir(src_id: &str, p: &Value, with_owner: bool) -> Option<BrowseEntry> {
    let id = get_str(p, "id")?;
    let mut name = get_str(p, "name").unwrap_or_else(|| "Playlist".into());
    if with_owner
        && let Some(owner) = p
            .get("owner")
            .and_then(|o| get_str(o, "name"))
            .filter(|s| !s.is_empty())
    {
        name = format!("{name} — {owner}");
    }
    cache_cover("playlist", &id, playlist_image_of(p));
    Some(dir(src_id, &format!("playlist/{id}"), &name))
}

pub(super) fn label_dir(src_id: &str, l: &Value) -> Option<BrowseEntry> {
    let id = get_str(l, "id")?;
    let name = get_str(l, "name").unwrap_or_else(|| "Label".into());
    cache_cover("label", &id, image_of(l));
    Some(dir(src_id, &format!("label/{id}"), &name))
}

pub(super) fn award_dir(src_id: &str, a: &Value) -> Option<BrowseEntry> {
    let id = get_str(a, "id")?;
    let name = get_str(a, "name")
        .or_else(|| a.get("magazine").and_then(|m| get_str(m, "name")))
        .unwrap_or_else(|| "Distinction".into());
    cache_cover("award", &id, image_of(a));
    Some(dir(src_id, &format!("award/{id}"), &name))
}

/// Magazine article: non-playable entry (kept by the browse filter, #510).
pub(super) fn story_entry(src_id: &str, s: &Value) -> Option<BrowseEntry> {
    let id = get_str(s, "id")?;
    let title = get_str(s, "title").unwrap_or_else(|| "Article".into());
    cache_cover("story", &id, image_of(s));
    Some(BrowseEntry {
        name: title,
        uri: make_uri(src_id, &format!("story/{id}")),
        is_dir: false,
        size: None,
        format: None,
        is_audio: false,
        meta: None,
    })
}

/// Localized name of a playlist tag: `name_json` is a JSON string of
/// locales (`{"fr": "...", "en": "..."}`).
pub(super) fn tag_name(tag: &Value) -> String {
    if let Some(nj) = get_str(tag, "name_json")
        && let Ok(locales) = serde_json::from_str::<Value>(&nj)
    {
        for loc in ["fr", "en"] {
            if let Some(n) = locales
                .get(loc)
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
            {
                return n.to_string();
            }
        }
    }
    get_str(tag, "name")
        .or_else(|| get_str(tag, "slug"))
        .unwrap_or_else(|| "Tag".into())
}

pub(super) fn tag_dir(src_id: &str, tag: &Value) -> Option<BrowseEntry> {
    let slug = get_str(tag, "slug")?;
    Some(dir(src_id, &format!("discover/tag/{slug}"), &tag_name(tag)))
}

/// The tags of the discover page, in Qobuz's order. `/playlist/getTags` writes
/// `is_discover` and `position` as texts (#1152).
pub(super) fn discover_tags(src_id: &str, body: &Value) -> Vec<BrowseEntry> {
    let all = body.get("tags").and_then(Value::as_array);
    let mut tags: Vec<&Value> = all
        .into_iter()
        .flatten()
        .filter(|t| t["is_discover"] == true || t["is_discover"] == "true")
        .collect();
    // a tag without a place goes last
    tags.sort_by_key(|t| {
        get_str(t, "position")
            .and_then(|p| p.parse().ok())
            .unwrap_or(u32::MAX)
    });
    tags.into_iter()
        .filter_map(|t| tag_dir(src_id, t))
        .collect()
}

/// Audio format of a track from its own hi-res fields, else its album's.
pub(super) fn track_format(t: &Value) -> Option<AudioFormat> {
    let album = t.get("album");
    let sr = get_f64(t, "maximum_sampling_rate")
        .or_else(|| album.and_then(|a| get_f64(a, "maximum_sampling_rate")));
    let bits = get_f64(t, "maximum_bit_depth")
        .or_else(|| album.and_then(|a| get_f64(a, "maximum_bit_depth")));
    match (sr, bits) {
        (Some(sr), Some(bits)) if sr > 0.0 && bits > 0.0 => Some(AudioFormat::Pcm {
            sample_rate: rate_hz(sr),
            bits: bits as u8,
            channels: 2,
            codec: None,
        }),
        _ => None,
    }
}

/// Codec of a Qobuz stream from its `format_id` (5 = MP3, 6/7/27 = FLAC),
/// else from its `mime_type` (#727).
fn stream_codec(body: &Value) -> Option<Codec> {
    match get_f64(body, "format_id").map(|v| v as u32) {
        Some(5) => return Some(Codec::Mp3),
        Some(6 | 7 | 27) => return Some(Codec::Flac),
        _ => {}
    }
    match get_str(body, "mime_type")?.as_str() {
        "audio/flac" | "audio/x-flac" => Some(Codec::Flac),
        "audio/mpeg" | "audio/mp3" => Some(Codec::Mp3),
        _ => None,
    }
}

/// Format of a `track/getFileUrl` answer; `None` when it gives no rate/depth
/// (no format is invented, #780).
pub(super) fn stream_format(body: &Value) -> Option<AudioFormat> {
    match (get_f64(body, "sampling_rate"), get_f64(body, "bit_depth")) {
        (Some(sr), Some(bits)) if sr > 0.0 && bits > 0.0 => Some(AudioFormat::Pcm {
            sample_rate: rate_hz(sr),
            bits: bits as u8,
            channels: 2,
            codec: stream_codec(body),
        }),
        _ => None,
    }
}

/// Playlist track entry: `pos. Artiste — Titre (mm:ss)` like play.qobuz.com.
pub(super) fn playlist_track_entry(src_id: &str, t: &Value) -> Option<BrowseEntry> {
    let t = t.get("track").unwrap_or(t);
    let id = get_str(t, "id")?;
    let title = get_str(t, "title").unwrap_or_else(|| "Piste".into());
    let artist = artist_name_of(t);
    let dur = get_f64(t, "duration").unwrap_or(0.0);
    let dur_str = format!("({:02}:{:02})", (dur / 60.0) as u32, (dur % 60.0) as u32);
    let name = match get_u64(t, "position") {
        Some(p) => format!("{p}. {} — {} {}", artist, title, dur_str),
        None => format!("{} — {} {}", artist, title, dur_str),
    };
    let name = if artist.is_empty() {
        format!("{title} {dur_str}")
    } else {
        name
    };
    if let Some(album) = t.get("album") {
        cache_cover("track", &id, image_of(album));
    }
    Some(track_entry(
        src_id,
        &id,
        &name,
        track_format(t),
        track_meta(t, None),
    ))
}

/// Dedup entries by uri (a followed release appears under both its
/// artist and its label, #510).
pub(super) fn dedup_entries(mut out: Vec<BrowseEntry>) -> Vec<BrowseEntry> {
    let mut seen = std::collections::HashSet::new();
    out.retain(|e| seen.insert(e.uri.clone()));
    out
}
