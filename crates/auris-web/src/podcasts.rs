//! Podcasts (#81): search via the iTunes API, RSS feeds (crate `rss`),
//! subscriptions persisted in `<data-dir>/podcasts.json`, and episode
//! playback through the engine (direct http URL, like radios).
//!
//! - `GET    /api/podcasts?q=&limit=`        iTunes search (or subscriptions if q is empty)
//! - `GET    /api/podcasts/feed?url=`         episodes of an RSS feed (300 s cache)
//! - `GET    /api/podcasts/subscriptions`     subscriptions
//! - `POST   /api/podcasts/subscribe`         subscribe {feed_url, title, artwork, author}
//! - `DELETE /api/podcasts/subscriptions/{id}`
//! - `POST   /api/podcasts/play`              play an episode {url, title, show, duration_secs}

use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::{
    Json, Router,
    extract::{Path as AxumPath, Query, State},
    routing::{delete, get, post},
};
use serde::{Deserialize, Serialize};

use auris_core::{AurisError, MutexExt, PlayerState, Track, json_store};

use crate::{ApiResult, AppState};

mod feed;

pub use feed::*;

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/api/podcasts", get(get_podcasts))
        .route("/api/podcasts/feed", get(get_feed))
        .route("/api/podcasts/subscriptions", get(get_subscriptions))
        .route("/api/podcasts/subscribe", post(post_subscribe))
        .route(
            "/api/podcasts/subscriptions/{id}",
            delete(delete_subscription),
        )
        .route("/api/podcasts/play", post(post_play))
}

/// A podcast show (iTunes search result or subscription).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PodcastShow {
    pub id: String,
    pub title: String,
    pub author: String,
    pub feed_url: String,
    pub artwork: String,
    pub description: String,
    #[serde(default)]
    pub subscribed: bool,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct SubsFile {
    #[serde(default)]
    shows: Vec<PodcastShow>,
}

fn subs_path(data_dir: &Path) -> std::path::PathBuf {
    data_dir.join("podcasts.json")
}

fn load_subs(data_dir: &Path) -> auris_core::Result<Vec<PodcastShow>> {
    json_store::load::<SubsFile>(&subs_path(data_dir)).map(|f| f.shows)
}

fn save_subs(data_dir: &Path, shows: &[PodcastShow]) -> auris_core::Result<()> {
    let f = SubsFile {
        shows: shows.to_vec(),
    };
    json_store::save(&subs_path(data_dir), &f)
}

fn show_id(feed_url: &str) -> String {
    let mut h = DefaultHasher::new();
    feed_url.hash(&mut h);
    format!("pod-{:016x}", h.finish())
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Minimal percent-encoding for query strings.
fn pct(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Memory cache of HTTP responses (url -> (ts, body)).
static POD_CACHE: LazyLock<Mutex<HashMap<String, (i64, String)>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Blocking GET with timeouts (to be called via `crate::offload_io`).
fn http_get(url: &str, ua: &str) -> auris_core::Result<String> {
    let url = auris_core::check_fetch_url(url)?;
    let client = reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .redirect(auris_sources::redirect_policy())
        .timeout(Duration::from_secs(30))
        .user_agent(ua)
        .build()
        .map_err(|e| AurisError::other(format!("client http: {e}")))?;
    let resp = client
        .get(url)
        .send()
        .map_err(|e| AurisError::other(auris_sources::get_error(url, e)))?;
    if !resp.status().is_success() {
        return Err(AurisError::other(auris_sources::status_error(
            url,
            resp.status(),
        )));
    }
    resp.text()
        .map_err(|e| AurisError::other(auris_sources::get_error(url, e)))
}

/// GET with memory cache (TTL in seconds).
fn pod_get_sync(url: &str, ttl: i64) -> auris_core::Result<String> {
    if let Some((ts, body)) = POD_CACHE.lock_or_recover().get(url)
        && now_secs() - *ts < ttl
    {
        return Ok(body.clone());
    }
    let body = http_get(
        url,
        concat!("auris/", env!("CARGO_PKG_VERSION"), " (podcasts)"),
    )?;
    POD_CACHE
        .lock_or_recover()
        .insert(url.to_string(), (now_secs(), body.clone()));
    Ok(body)
}

async fn pod_get(url: String, ttl: i64) -> ApiResult<String> {
    crate::offload_io(move || pod_get_sync(&url, ttl)).await
}

// ---------- iTunes search ----------

#[derive(Debug, Deserialize)]
struct ItunesResp {
    #[serde(default)]
    results: Vec<ItunesItem>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ItunesItem {
    #[serde(default)]
    collection_name: Option<String>,
    #[serde(default)]
    artist_name: Option<String>,
    #[serde(default)]
    feed_url: Option<String>,
    #[serde(default)]
    artwork_url100: Option<String>,
    #[serde(default)]
    artwork_url600: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct PodcastsQuery {
    #[serde(default)]
    q: String,
    #[serde(default)]
    limit: Option<i64>,
}

/// `GET /api/podcasts?q=…&limit=…` — q empty = subscriptions; otherwise iTunes search.
pub async fn get_podcasts(
    State(s): State<AppState>,
    Query(q): Query<PodcastsQuery>,
) -> ApiResult<Json<Vec<PodcastShow>>> {
    let term = q.q.trim().to_string();
    if term.is_empty() {
        let mut subs = load_subs(&s.data_dir)?;
        for x in subs.iter_mut() {
            x.subscribed = true;
        }
        return Ok(Json(subs));
    }
    let limit = q.limit.unwrap_or(30).clamp(1, 100);
    let url = format!(
        "https://itunes.apple.com/search?media=podcast&entity=podcast&term={}&limit={}",
        pct(&term),
        limit
    );
    let body = pod_get(url, 300).await?;
    let resp: ItunesResp = serde_json::from_str(&body)
        .map_err(|e| AurisError::other(format!("iTunes search: {e}")))?;
    // only flags the followed shows: the search works without them
    let subs = load_subs(&s.data_dir).unwrap_or_default();
    let sub_urls: std::collections::HashSet<&str> =
        subs.iter().map(|x| x.feed_url.as_str()).collect();
    let shows = resp
        .results
        .into_iter()
        .filter_map(|it| {
            let feed_url = it.feed_url.unwrap_or_default();
            if feed_url.is_empty() {
                return None;
            }
            let title = it.collection_name.unwrap_or_default();
            if title.trim().is_empty() {
                return None;
            }
            let artwork = it.artwork_url600.or(it.artwork_url100).unwrap_or_default();
            Some(PodcastShow {
                id: show_id(&feed_url),
                title,
                author: it.artist_name.unwrap_or_default(),
                artwork,
                description: String::new(),
                subscribed: sub_urls.contains(feed_url.as_str()),
                feed_url,
            })
        })
        .collect();
    Ok(Json(shows))
}

// ---------- Subscriptions ----------

/// `GET /api/podcasts/subscriptions` — followed shows.
pub async fn get_subscriptions(State(s): State<AppState>) -> ApiResult<Json<Vec<PodcastShow>>> {
    let mut subs = load_subs(&s.data_dir)?;
    for x in subs.iter_mut() {
        x.subscribed = true;
    }
    Ok(Json(subs))
}

#[derive(Debug, Deserialize)]
pub struct SubscribeBody {
    pub feed_url: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub artwork: String,
    #[serde(default)]
    pub author: String,
}

/// `POST /api/podcasts/subscribe` — follows a show (idempotent on feed_url).
pub async fn post_subscribe(
    State(s): State<AppState>,
    Json(b): Json<SubscribeBody>,
) -> ApiResult<Json<Vec<PodcastShow>>> {
    let feed_url = b.feed_url.trim().to_string();
    if !(feed_url.starts_with("http://") || feed_url.starts_with("https://")) {
        return Err(AurisError::InvalidUri(format!("feed_url invalide : {feed_url}")).into());
    }
    let mut subs = load_subs(&s.data_dir)?;
    let id = show_id(&feed_url);
    let title = if b.title.trim().is_empty() {
        feed_url.clone()
    } else {
        b.title.trim().to_string()
    };
    let show = PodcastShow {
        id,
        title,
        author: b.author.trim().to_string(),
        feed_url,
        artwork: b.artwork.trim().to_string(),
        description: String::new(),
        subscribed: true,
    };
    subs.retain(|x| x.id != show.id);
    subs.insert(0, show);
    save_subs(&s.data_dir, &subs)?;
    Ok(Json(subs))
}

/// `DELETE /api/podcasts/subscriptions/{id}` — removes a subscription.
pub async fn delete_subscription(
    State(s): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<Vec<PodcastShow>>> {
    let mut subs = load_subs(&s.data_dir)?;
    let before = subs.len();
    subs.retain(|x| x.id != id);
    if subs.len() == before {
        return Err(AurisError::other(format!("abonnement introuvable : {id}")).into());
    }
    save_subs(&s.data_dir, &subs)?;
    Ok(Json(subs))
}

// ---------- Playback ----------

#[derive(Debug, Deserialize)]
pub struct PlayEpisodeBody {
    pub url: String,
    pub title: String,
    #[serde(default)]
    pub show: String,
    #[serde(default)]
    pub duration_secs: Option<f64>,
}

/// `POST /api/podcasts/play` — plays an episode (replaces the queue with this track).
pub async fn post_play(
    State(s): State<AppState>,
    Json(b): Json<PlayEpisodeBody>,
) -> ApiResult<Json<PlayerState>> {
    let url = b.url.trim().to_string();
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err(AurisError::InvalidUri(format!("URL invalide : {url}")).into());
    }
    let title = if b.title.trim().is_empty() {
        url.clone()
    } else {
        b.title.trim().to_string()
    };
    let show = if b.show.trim().is_empty() {
        "Podcast".to_string()
    } else {
        b.show.trim().to_string()
    };
    let mut t = Track::new(url, "podcast".to_string());
    t.title = title;
    t.artist = show.clone();
    t.album = show;
    t.album_artist = "Podcast".into();
    t.duration_secs = b.duration_secs.filter(|d| *d > 0.0);
    t.genre = Some("Podcast".into());
    t.finalize_keys();
    s.engine.play_queue(vec![t], 0);
    Ok(Json(s.engine.state()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn show_id_stable() {
        assert_eq!(show_id("https://x/feed"), show_id("https://x/feed"));
        assert_ne!(show_id("https://x/a"), show_id("https://x/b"));
    }
}

#[cfg(test)]
mod itunes_parse_tests {
    #[test]
    fn itunes_camelcase_fields_parse() {
        let body = r#"{"resultCount":1,"results":[{"wrapperType":"track","kind":"podcast","collectionName":"Le code a changé","artistName":"France Inter","feedUrl":"https://radiofrance-podcast.net/podcast09/rss_12621.xml","artworkUrl100":"https://x/100.png","artworkUrl600":"https://x/600.png"}]}"#;
        let resp: super::ItunesResp = serde_json::from_str(body).unwrap();
        assert_eq!(resp.results.len(), 1);
        let it = &resp.results[0];
        assert_eq!(it.collection_name.as_deref(), Some("Le code a changé"));
        assert_eq!(
            it.feed_url.as_deref(),
            Some("https://radiofrance-podcast.net/podcast09/rss_12621.xml")
        );
        assert_eq!(it.artwork_url600.as_deref(), Some("https://x/600.png"));
    }
}
