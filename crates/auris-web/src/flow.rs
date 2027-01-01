//! Flow (#120): infinite personalized mix ("personal radio") that learns from skips.
//!
//! - **Local taste profile**: favorites + history + skips, coming only from
//!   the local library (no cloud, no account);
//! - **Scoring**: favorites and history count positive, skips negative (heavy penalty
//!   on both the track AND the artist);
//! - **Infinite queue**: generates `limit` tracks (at least 20), re-generable every
//!   hour via `POST /api/flow/refresh` while playback is active;
//! - **Never starts by itself**: only via `POST /api/flow` (Flow button).
//!
//! A skip is recorded when "next" is requested manually before 90% of
//! the track (see the `/api/player/next` handler in `player_routes.rs`).

use std::collections::{BTreeMap, HashSet};
use std::sync::Mutex;

use axum::{
    Json, Router,
    extract::State,
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};

use auris_core::{AurisError, MutexExt, PlayStatus, Track};
use auris_library::Library;

use crate::mix::{MixSeed, hash, score_track, split_genres};
use crate::{ApiResult, AppState};

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/api/flow", get(get_flow).post(post_flow))
        .route("/api/flow/stop", post(post_flow_stop))
        .route("/api/flow/refresh", post(post_flow_refresh))
}

/// A manual "next" before this fraction of the track counts as a skip.
pub const SKIP_FRACTION: f64 = 0.9;
pub const DEFAULT_LIMIT: usize = 50;
pub const MIN_LIMIT: usize = 20;
pub const MAX_LIMIT: usize = 500;

/// Local taste profile built from the library (#120).
#[derive(Debug, Clone, Default)]
pub struct TasteProfile {
    pub fav_tracks: HashSet<String>,
    /// favorite artist keys (lowercase)
    pub fav_artists: HashSet<String>,
    pub fav_albums: HashSet<String>,
    /// track_id -> play count (history)
    pub history: BTreeMap<String, u32>,
    /// track_id -> skip count
    pub skips: BTreeMap<String, u32>,
    /// artist_key -> cumulative skip count over their tracks
    pub artist_skips: BTreeMap<String, u32>,
    /// genre (lowercase) -> weight (plays + favorites)
    pub genres: BTreeMap<String, u32>,
}

/// Builds the taste profile from favorites + history + skips.
pub fn build_profile(lib: &Library) -> TasteProfile {
    let favs = lib.favorites();
    let mut p = TasteProfile {
        fav_tracks: favs.tracks.iter().cloned().collect(),
        fav_albums: favs.albums.iter().cloned().collect(),
        ..Default::default()
    };
    for a in lib.favorite_artists() {
        p.fav_artists.insert(a.name.trim().to_lowercase());
    }
    for (t, _) in lib.history_tracks(500) {
        *p.history.entry(t.id.clone()).or_insert(0) += 1;
        for g in split_genres(t.genre.as_deref()) {
            *p.genres.entry(g).or_insert(0) += 1;
        }
    }
    for t in lib.favorite_tracks() {
        for g in split_genres(t.genre.as_deref()) {
            *p.genres.entry(g).or_insert(0) += 2;
        }
    }
    p.skips = lib.skip_counts();
    for (tid, c) in &p.skips {
        if let Some(t) = lib.track(tid) {
            *p.artist_skips.entry(t.artist_key).or_insert(0) += *c;
        }
    }
    p
}

/// Flow score of a track: favorites/history positive, skips negative.
/// An optional seed (artist/album/track page) adds a similarity bonus.
pub fn score_flow(t: &Track, p: &TasteProfile, seed: Option<&MixSeed>) -> i64 {
    let mut score = 0i64;
    if p.fav_tracks.contains(&t.id) {
        score += 100;
    }
    if p.fav_artists.contains(&t.artist_key) {
        score += 40;
    }
    if p.fav_albums.contains(&t.album_key) {
        score += 25;
    }
    if let Some(h) = p.history.get(&t.id) {
        score += (*h as i64 * 5).min(30);
    }
    if let Some(s) = p.skips.get(&t.id) {
        score -= (*s as i64 * 40).min(160);
    }
    if let Some(s) = p.artist_skips.get(&t.artist_key) {
        score -= (*s as i64 * 20).min(80);
    }
    let t_genres = split_genres(t.genre.as_deref());
    let gw: i64 = t_genres
        .iter()
        .filter_map(|g| p.genres.get(g))
        .map(|w| *w as i64)
        .sum();
    score += gw.min(30);
    if let Some(seed) = seed {
        score += score_track(t, seed);
    }
    score
}

/// Generates the Flow queue: `limit` tracks (min 20) scored, no duplicate id,
/// deterministic sort (score desc, hash asc). Fallback: pad with hash if the
/// scored library is not enough.
pub fn generate_flow(
    all: Vec<Track>,
    p: &TasteProfile,
    limit: usize,
    seed: Option<&MixSeed>,
) -> Vec<Track> {
    let limit = limit.clamp(MIN_LIMIT, MAX_LIMIT);
    let seed_name = seed.map(|s| s.name.as_str()).unwrap_or("flow");
    let mut seen: HashSet<String> = HashSet::new();
    let mut scored: Vec<(i64, u64, Track)> = Vec::new();
    for t in all {
        if !seen.insert(t.id.clone()) {
            continue; // no duplicates
        }
        let sc = score_flow(&t, p, seed);
        scored.push((sc, hash(&t.id, seed_name), t));
    }
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut out: Vec<Track> = scored
        .iter()
        .take(limit)
        .map(|(_, _, t)| t.clone())
        .collect();
    if out.len() < limit {
        // fallback: pad with the rest of the library, sorted by hash
        let chosen: HashSet<String> = out.iter().map(|t| t.id.clone()).collect();
        let mut rest: Vec<(u64, Track)> = scored
            .into_iter()
            .filter(|(_, _, t)| !chosen.contains(&t.id))
            .map(|(_, h, t)| (h, t))
            .collect();
        rest.sort_by_key(|(h, _)| *h);
        out.extend(rest.into_iter().take(limit - out.len()).map(|(_, t)| t));
    }
    out
}

/// Active Flow state (infinite queue currently playing).
#[derive(Debug, Clone)]
pub struct FlowActive {
    pub started_at: i64,
    pub generated_at: i64,
    pub count: usize,
    /// eventual seed (Flow button on an artist/album/track page)
    pub seed: Option<(String, String)>, // (kind, id)
}

/// Builds the MixSeed from (kind, id), without a network call (similar_artists empty).
pub fn seed_from_ctx(lib: &Library, kind: &str, id: &str) -> Option<MixSeed> {
    match kind {
        "track" => lib.track(id).map(|t| MixSeed {
            name: format!("{} — {}", t.artist, t.title),
            artist_key: t.artist_key.clone(),
            album_key: Some(t.album_key.clone()),
            genres: split_genres(t.genre.as_deref()),
            exclude_track_id: Some(t.id.clone()),
            similar_artists: Vec::new(),
        }),
        "album" => lib.album(id).map(|(a, ts)| {
            let mut genres: Vec<String> = ts
                .iter()
                .flat_map(|t| split_genres(t.genre.as_deref()))
                .collect();
            genres.sort();
            genres.dedup();
            MixSeed {
                name: format!("{} — {}", a.artist, a.title),
                artist_key: a.artist.to_lowercase(),
                album_key: Some(a.id.clone()),
                genres,
                exclude_track_id: None,
                similar_artists: Vec::new(),
            }
        }),
        "artist" => lib.artist(id).map(|(a, _)| MixSeed {
            name: a.name.clone(),
            artist_key: a.name.to_lowercase(),
            album_key: None,
            genres: Vec::new(),
            exclude_track_id: None,
            similar_artists: Vec::new(),
        }),
        _ => None,
    }
}

/// Flow JSON status (GET /api/flow, start/stop/refresh responses).
pub fn flow_status(s: &AppState) -> Value {
    let active = s.flow.lock_or_recover().clone();
    let skips = s.library.skip_counts();
    let total_skips: u32 = skips.values().sum();
    let mut top: Vec<(String, u32)> = skips.into_iter().collect();
    top.sort_by_key(|(_, c)| std::cmp::Reverse(*c));
    let top_skips: Vec<Value> = top
        .into_iter()
        .take(5)
        .map(|(tid, c)| {
            let (title, artist) = s
                .library
                .track(&tid)
                .map(|t| (t.title, t.artist))
                .unwrap_or_else(|| (tid.clone(), String::new()));
            json!({ "track_id": tid, "count": c, "title": title, "artist": artist })
        })
        .collect();
    match active {
        Some(f) => json!({
            "active": true,
            "started_at": f.started_at,
            "generated_at": f.generated_at,
            "count": f.count,
            "seed": f.seed,
            "total_skips": total_skips,
            "top_skips": top_skips,
        }),
        None => json!({
            "active": false,
            "total_skips": total_skips,
            "top_skips": top_skips,
        }),
    }
}

#[derive(Debug, Deserialize)]
pub struct FlowBody {
    pub limit: Option<usize>,
    pub seed: Option<FlowSeedBody>,
}

#[derive(Debug, Deserialize)]
pub struct FlowSeedBody {
    pub kind: String,
    pub id: String,
}

/// POST /api/flow — starts Flow: generates the queue and starts playback.
pub async fn post_flow(
    State(s): State<AppState>,
    Json(body): Json<FlowBody>,
) -> ApiResult<Json<Value>> {
    let limit = body
        .limit
        .unwrap_or(DEFAULT_LIMIT)
        .clamp(MIN_LIMIT, MAX_LIMIT);
    let seed = body
        .seed
        .as_ref()
        .and_then(|sd| seed_from_ctx(&s.library, &sd.kind, &sd.id));
    let profile = build_profile(&s.library);
    let tracks = generate_flow(s.library.tracks(), &profile, limit, seed.as_ref());
    if tracks.is_empty() {
        return Err(AurisError::other("bibliothèque vide, Flow impossible").into());
    }
    let count = tracks.len();
    s.engine.play_queue(tracks, 0);
    let now = chrono::Utc::now().timestamp();
    *s.flow.lock_or_recover() = Some(FlowActive {
        started_at: now,
        generated_at: now,
        count,
        seed: body.seed.map(|sd| (sd.kind, sd.id)),
    });
    Ok(Json(flow_status(&s)))
}

/// POST /api/flow/stop — stops Flow (manual playback afterwards).
pub async fn post_flow_stop(State(s): State<AppState>) -> ApiResult<Json<Value>> {
    *s.flow.lock_or_recover() = None;
    Ok(Json(flow_status(&s)))
}

/// POST /api/flow/refresh — regenerates the queue tail if Flow is active AND playback
/// is ongoing (called every hour by the UI). Never starts anything by itself.
pub async fn post_flow_refresh(State(s): State<AppState>) -> ApiResult<Json<Value>> {
    let active = s.flow.lock_or_recover().clone();
    let Some(f) = active else {
        return Ok(Json(flow_status(&s)));
    };
    let st = s.engine.state();
    if st.status != PlayStatus::Playing {
        return Ok(Json(flow_status(&s)));
    }
    let seed = f
        .seed
        .as_ref()
        .and_then(|(k, id)| seed_from_ctx(&s.library, k, id));
    let profile = build_profile(&s.library);
    let mut tracks = generate_flow(s.library.tracks(), &profile, DEFAULT_LIMIT, seed.as_ref());
    // the current track stays on top: it is not regenerated into the tail
    if let Some(cur) = &st.current {
        tracks.retain(|t| t.id != cur.id);
    }
    let count = tracks.len();
    s.engine.replace_upcoming(tracks);
    let now = chrono::Utc::now().timestamp();
    *s.flow.lock_or_recover() = Some(FlowActive {
        generated_at: now,
        count,
        ..f
    });
    Ok(Json(flow_status(&s)))
}

/// GET /api/flow — current status (active, last generation, skips).
pub async fn get_flow(State(s): State<AppState>) -> ApiResult<Json<Value>> {
    Ok(Json(flow_status(&s)))
}

/// Records a manual skip (Flow #120) if playback is ongoing and
/// the "next" happens before SKIP_FRACTION of the track.
pub fn record_manual_skip(s: &AppState) {
    let st = s.engine.state();
    if st.status != PlayStatus::Playing {
        return;
    }
    let Some(cur) = &st.current else {
        return;
    };
    let dur = if st.duration_secs > 0.0 {
        st.duration_secs
    } else {
        cur.duration_secs.unwrap_or(0.0)
    };
    if dur > 0.0 && st.position_secs < dur * SKIP_FRACTION {
        let (library, id) = (s.library.clone(), cur.id.clone());
        // not waited for: the next track must not wait for the disk
        tokio::spawn(auris_sources::blocking(move || library.record_skip(&id)));
    }
}

/// Flow hub (active state) — stored in `AppState`.
pub type FlowHub = Mutex<Option<FlowActive>>;

#[cfg(test)]
mod tests {
    use super::*;

    fn tr(id: &str, artist: &str, album: &str, genre: Option<&str>) -> Track {
        Track {
            id: id.into(),
            title: format!("titre {id}"),
            artist: artist.into(),
            artist_key: artist.to_lowercase(),
            album: album.into(),
            album_artist: artist.into(),
            duration_secs: Some(200.0),
            track_number: Some(1),
            disc_number: Some(1),
            year: Some(2020),
            genre: genre.map(|g| g.into()),
            uri: format!("auris://local/{id}"),
            source_id: "local".into(),
            format: None,
            size_bytes: Some(1000),
            album_key: format!("{}|{}", album.to_lowercase(), artist.to_lowercase()),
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
            added_at: 0,
            modified_at: None,
        }
    }

    fn profile() -> TasteProfile {
        let mut p = TasteProfile::default();
        p.fav_tracks.insert("t1".into());
        p.fav_artists.insert("artiste a".into());
        p.history.insert("t2".into(), 3);
        p.skips.insert("t3".into(), 2);
        p.artist_skips.insert("artiste b".into(), 2);
        p.genres.insert("rock".into(), 4);
        p
    }

    #[test]
    fn score_favori_positif_skip_negatif() {
        let p = profile();
        let fav = tr("t1", "x", "y", None);
        let hist = tr("t2", "x", "y", None);
        let skipped = tr("t3", "artiste b", "y", None);
        let neutral = tr("t9", "x", "y", None);
        assert!(score_flow(&fav, &p, None) > score_flow(&neutral, &p, None));
        assert!(score_flow(&hist, &p, None) > score_flow(&neutral, &p, None));
        assert!(score_flow(&skipped, &p, None) < score_flow(&neutral, &p, None));
        // does a skip penalize more than a favorite rewards? no: favorite > skip
        assert!(score_flow(&fav, &p, None) > score_flow(&skipped, &p, None));
    }

    #[test]
    fn generate_taille_et_sans_doublons() {
        let p = profile();
        let all: Vec<Track> = (0..40)
            .map(|i| {
                tr(
                    &format!("t{i}"),
                    if i % 2 == 0 { "Artiste A" } else { "b" },
                    "alb",
                    Some("rock"),
                )
            })
            .collect();
        let out = generate_flow(all.clone(), &p, 25, None);
        assert_eq!(out.len(), 25);
        let ids: HashSet<&str> = out.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids.len(), out.len(), "pas de doublons");
        // the favorite t1 comes first
        assert_eq!(out[0].id, "t1");
        // min 20 even with a smaller requested limit
        let out20 = generate_flow(all.clone(), &p, 5, None);
        assert!(out20.len() >= MIN_LIMIT);
        // library smaller than the limit -> the whole library, no duplicate
        let small: Vec<Track> = (0..8)
            .map(|i| tr(&format!("s{i}"), "a", "b", None))
            .collect();
        let out8 = generate_flow(small, &p, 50, None);
        assert_eq!(out8.len(), 8);
    }

    #[test]
    fn generate_deterministe() {
        let p = profile();
        let all: Vec<Track> = (0..30)
            .map(|i| tr(&format!("d{i}"), "a", "b", Some("rock")))
            .collect();
        let a = generate_flow(all.clone(), &p, 20, None);
        let b = generate_flow(all, &p, 20, None);
        let ia: Vec<&str> = a.iter().map(|t| t.id.as_str()).collect();
        let ib: Vec<&str> = b.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ia, ib);
    }
}
