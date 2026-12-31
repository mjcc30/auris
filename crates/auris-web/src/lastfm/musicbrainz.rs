//! MusicBrainz client (#26): public WS2 (no key, User-Agent mandatory,
//! 1 req/s), shared by the track record, the artist page, the mix and the
//! artist radio.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use auris_core::{MusicBrainzSettings, MutexExt, RwLockExt, Track};
use serde_json::{Value, json};

use super::urlencode;
use crate::AppState;

const MB_API_DEFAULT: &str = "https://musicbrainz.org/ws/2";
/// MusicBrainz asks for 1 req/s max; we budget 1.1 s.
const MB_MIN_INTERVAL: Duration = Duration::from_millis(1100);
/// MusicBrainz cache TTL per track_id.
const MB_CACHE_TTL_SECS: i64 = 600;
/// Longest wait before the second try, whatever `Retry-After` says: a person
/// is waiting.
const MB_MAX_RETRY_WAIT: Duration = Duration::from_secs(3);

pub struct MbClient {
    http: reqwest::Client,
    base: String,
    /// rate-limit 1 req/s (1.1 s budget) shared between all requests.
    last_req: Arc<Mutex<Instant>>,
}

impl MbClient {
    pub fn new(cfg: &MusicBrainzSettings) -> Self {
        let http = reqwest::Client::builder()
            // out of reach: the person does not wait the whole timeout (#1132)
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(15))
            .user_agent("auris/0.1 (https://auris.audio)")
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        MbClient {
            http,
            base: cfg
                .api_url
                .clone()
                .filter(|u| !u.trim().is_empty())
                .unwrap_or_else(|| MB_API_DEFAULT.into())
                .trim_end_matches('/')
                .to_string(),
            last_req: Arc::new(Mutex::new(Instant::now() - MB_MIN_INTERVAL)),
        }
    }

    /// Sends one request in the next free slot.
    async fn send(&self, url: &str) -> Result<reqwest::Response, String> {
        let slot = {
            let mut last = self.last_req.lock_or_recover();
            // the slot is booked: callers waiting together take one each
            *last = (*last + MB_MIN_INTERVAL).max(Instant::now());
            *last
        };
        tokio::time::sleep_until(slot.into()).await;
        self.http
            .get(url)
            .send()
            .await
            .map_err(|e| format!("musicbrainz http: {e}"))
    }

    /// The JSON of an answer, `null` when not found. A refusal (503 when
    /// MusicBrainz is busy) is an error, never a result.
    async fn read(resp: reqwest::Response) -> Result<Value, String> {
        let status = resp.status();
        if status == reqwest::StatusCode::NOT_FOUND {
            return Ok(Value::Null);
        }
        let body = resp
            .text()
            .await
            .map_err(|e| format!("musicbrainz body: {e}"))?;
        if !status.is_success() {
            return Err(format!("musicbrainz HTTP {status}: {body}"));
        }
        serde_json::from_str(&body)
            .map_err(|_| format!("musicbrainz réponse non JSON (HTTP {status}): {body}"))
    }

    async fn get(&self, url: &str) -> Result<Value, String> {
        Self::read(self.send(url).await?).await
    }

    /// Recording entry by MBID (with artists, release-group, tags, ISRC, rating).
    pub async fn recording(&self, mbid: &str) -> Result<Value, String> {
        let url = format!(
            "{}/recording/{}?fmt=json&inc=artist-credits+release-groups+tags+isrcs+ratings",
            self.base,
            urlencode(mbid)
        );
        self.get(&url).await
    }

    /// Recording search by artist + title (fallback when no tagged MBID).
    pub async fn search(&self, artist: &str, title: &str) -> Result<Value, String> {
        let q = format!(
            "artist:\"{}\" AND recording:\"{}\"",
            artist.replace('"', ""),
            title.replace('"', "")
        );
        let url = format!(
            "{}/recording/?fmt=json&limit=3&query={}",
            self.base,
            urlencode(&q)
        );
        self.get(&url).await
    }

    /// Artist search by name (artist page #102): `artists` + score + tags.
    /// A busy MusicBrainz (503) is asked once more, after its `Retry-After`.
    pub async fn artist_search(&self, name: &str) -> Result<Value, String> {
        let q = format!("artist:\"{}\"", name.replace('"', ""));
        let url = format!(
            "{}/artist/?fmt=json&limit=5&query={}",
            self.base,
            urlencode(&q)
        );
        let mut resp = self.send(&url).await?;
        if resp.status() == reqwest::StatusCode::SERVICE_UNAVAILABLE {
            let asked = resp
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok()?.parse().ok())
                .map_or(Duration::from_secs(1), Duration::from_secs);
            tokio::time::sleep(asked.min(MB_MAX_RETRY_WAIT)).await;
            resp = self.send(&url).await?;
        }
        Self::read(resp).await
    }

    /// Artist entry by MBID: tags, rating, relations, genres, aliases (#102).
    pub async fn artist(&self, mbid: &str) -> Result<Value, String> {
        let url = format!(
            "{}/artist/{}?fmt=json&inc=artist-rels+tags+ratings+genres+aliases",
            self.base,
            urlencode(mbid)
        );
        self.get(&url).await
    }

    /// Release-groups of an artist (discography #102), albums only.
    pub async fn release_groups(&self, mbid: &str) -> Result<Value, String> {
        let url = format!(
            "{}/release-group/?artist={}&fmt=json&limit=50&type=album",
            self.base,
            urlencode(mbid)
        );
        self.get(&url).await
    }

    /// Artists sharing a tag (similar #102) — the requested name
    /// filtering is done by the caller.
    pub async fn artists_by_tag(&self, tag: &str) -> Result<Value, String> {
        let q = format!("tag:\"{}\" AND type:group", tag.replace('"', ""));
        let url = format!(
            "{}/artist/?fmt=json&limit=12&query={}",
            self.base,
            urlencode(&q)
        );
        self.get(&url).await
    }

    /// "Clean" entry for the UI, extracted from the raw WS2 response.
    pub fn summarize(v: &Value) -> Value {
        if v.is_null() {
            return Value::Null;
        }
        // either a direct recording, or the first result of a search
        let rec = if v.get("recordings").is_some() {
            v.get("recordings").and_then(|r| r.get(0)).cloned()
        } else {
            Some(v.clone())
        };
        let Some(r) = rec else { return Value::Null };
        let artist = r
            .get("artist-credit")
            .and_then(|c| c.get(0))
            .and_then(|a| a.get("name"))
            .and_then(|n| n.as_str())
            .unwrap_or("")
            .to_string();
        let rg = r.get("release-group");
        let release = rg
            .and_then(|g| g.get("title"))
            .and_then(|t| t.as_str())
            .unwrap_or("")
            .to_string();
        let date = rg
            .and_then(|g| g.get("first-release-date"))
            .and_then(|d| d.as_str())
            .unwrap_or("")
            .to_string();
        let label = rg
            .and_then(|g| g.get("label-info"))
            .and_then(|l| l.get(0))
            .and_then(|li| li.get("label"))
            .and_then(|l| l.get("name"))
            .and_then(|n| n.as_str())
            .unwrap_or("")
            .to_string();
        let tags: Vec<String> = r
            .get("tags")
            .and_then(|t| t.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|t| t.get("name").and_then(|n| n.as_str()))
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let isrcs: Vec<String> = r
            .get("isrcs")
            .and_then(|t| t.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|i| i.as_str())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let rating = r.get("rating").and_then(|x| x.get("value")).cloned();
        let rating_count = r.get("rating-count").cloned();
        json!({
            "mbid": r.get("id").cloned().unwrap_or(Value::Null),
            "title": r.get("title").cloned().unwrap_or(Value::Null),
            "artist": artist,
            "release": release,
            "release_date": date,
            "label": label,
            "length_ms": r.get("length").cloned().unwrap_or(Value::Null),
            "tags": tags,
            "isrcs": isrcs,
            "rating": rating,
            "rating_count": rating_count,
            "url": r.get("id").and_then(|i| i.as_str()).map(|i| format!("https://musicbrainz.org/recording/{i}")),
        })
    }
}

/// MusicBrainz cache (track_id → (ts, entry)) + shared client.
pub struct MbCache {
    pub client: MbClient,
    pub map: Mutex<std::collections::HashMap<String, (i64, Value)>>,
    /// Genre found for an artist radio (#1132), by artist name in lower case.
    /// A failure is never kept.
    pub(crate) radio_genres: Mutex<std::collections::HashMap<String, String>>,
}

impl MbCache {
    pub fn new(cfg: &MusicBrainzSettings) -> Self {
        MbCache {
            client: MbClient::new(cfg),
            map: Mutex::new(std::collections::HashMap::new()),
            radio_genres: Mutex::default(),
        }
    }

    /// Recording entry for a track: tagged MBID first, otherwise search
    /// artist+title, otherwise `null`. Result cached 10 min.
    pub async fn ficha(&self, t: &Track) -> Value {
        let now = chrono::Utc::now().timestamp();
        if let Some((ts, v)) = self.map.lock_or_recover().get(&t.id)
            && now - *ts < MB_CACHE_TTL_SECS
        {
            return v.clone();
        }
        let raw = if let Some(mbid) = &t.mb_track_id {
            match self.client.recording(mbid).await {
                Ok(v) if !v.is_null() => v,
                _ => match self.client.search(&t.artist, &t.title).await {
                    Ok(v) => v,
                    Err(e) => {
                        tracing::warn!("musicbrainz search: {e}");
                        Value::Null
                    }
                },
            }
        } else {
            match self.client.search(&t.artist, &t.title).await {
                Ok(v) => v,
                Err(e) => {
                    tracing::warn!("musicbrainz search: {e}");
                    Value::Null
                }
            }
        };
        let sum = MbClient::summarize(&raw);
        self.map
            .lock_or_recover()
            .insert(t.id.clone(), (now, sum.clone()));
        sum
    }
}

/// Is MusicBrainz enabled?
pub fn mb_enabled(s: &AppState) -> bool {
    s.settings.read_or_recover().musicbrainz.enabled
}

/// Current MusicBrainz config.
pub fn mb_cfg(s: &AppState) -> MusicBrainzSettings {
    s.settings.read_or_recover().musicbrainz.clone()
}

/// Builds (or updates) the state's MusicBrainz cache.
pub fn mb_cache(s: &AppState) -> Arc<MbCache> {
    let mut guard = s.mb_cache.lock_or_recover();
    if guard.is_none() {
        *guard = Some(Arc::new(MbCache::new(&mb_cfg(s))));
    }
    guard.clone().unwrap()
}

/// Invalidates the MusicBrainz cache (e.g. after a URL change in settings).
pub fn mb_cache_reset(s: &AppState) {
    *s.mb_cache.lock_or_recover() = None;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mb_summarize_recording_et_recherche() {
        let rec = json!({
            "id": "mbid-1",
            "title": "Airbag",
            "length": "287000",
            "artist-credit": [{"name": "Radiohead"}],
            "release-group": {
                "title": "OK Computer",
                "first-release-date": "1997-06-16",
                "label-info": [{"label": {"name": "Parlophone"}}]
            },
            "tags": [{"name": "rock"}, {"name": "alternative"}],
            "isrcs": ["GBAYE9700038"],
            "rating": {"value": 4.5},
            "rating-count": 1234
        });
        let s = MbClient::summarize(&rec);
        assert_eq!(s["artist"], "Radiohead");
        assert_eq!(s["release"], "OK Computer");
        assert_eq!(s["label"], "Parlophone");
        assert_eq!(s["isrcs"][0], "GBAYE9700038");
        assert_eq!(s["tags"].as_array().unwrap().len(), 2);
        // search envelope: first element kept
        let search = json!({"recordings": [rec.clone()]});
        let s2 = MbClient::summarize(&search);
        assert_eq!(s2["mbid"], "mbid-1");
        assert!(MbClient::summarize(&Value::Null).is_null());
    }
}
