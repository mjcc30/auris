//! Source Jamendo — #86 : musique Creative Commons via l'API v3.0
//! `api.jamendo.com/v3.0` (nécessite un `client_id`, inscription gratuite sur
//! developer.jamendo.com). Sans `client_id` configuré, la source refuse de
//! lister/chercher avec un message clair.
//!
//! Pièges de l'API v3.0 constatés par curl (#156) :
//! - `GET /v3.0/tracks/?order=...` renvoie **0 résultat** avec notre client_id
//!   (popularity_month, downloads_total, …) → la racine liste sans `order=`.
//! - `search=` et `namesearch=` sur `/v3.0/tracks/` renvoient **0 résultat** →
//!   la recherche passe par `/artists/?namesearch=` + `/albums/?namesearch=`
//!   puis pistes embarquées via `/artists/tracks/?id=` et `/albums/tracks/?id=`.
//! - `GET /v3.0/tracks/?id=<id>` renvoie **0 résultat** → le bon paramètre est
//!   `trackid=<id>` (champ `audio` du 1er résultat).
//!
//! - Racine : derniers titres `GET /v3.0/tracks/?format=json&limit=50`
//! - Recherche : `search/<q>` → artists/albums `namesearch` puis leurs pistes
//! - Lecture : `track/<id>` -> `GET /v3.0/tracks/?trackid=<id>&limit=1` -> `audio`
//!   (flux MP3 complet, lisible via le lecteur HTTP seekable).

use async_trait::async_trait;
use auris_core::{AurisError, BrowseEntry, Result, Source, SourceKind};
use serde_json::Value;

use crate::{http::HttpSource, make_uri, SeekRead, SourceBackend};

const API: &str = "https://api.jamendo.com/v3.0";

fn http() -> reqwest::blocking::Client {
    reqwest::blocking::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(30))
        .user_agent(concat!("auris/", env!("CARGO_PKG_VERSION"), " (jamendo)"))
        .build()
        .unwrap_or_else(|_| reqwest::blocking::Client::new())
}

fn pct(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn get_str<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(|x| x.as_str())
}

fn missing_client_id() -> AurisError {
    AurisError::other(
        "Jamendo: client_id manquant — inscription gratuite sur developer.jamendo.com, \
         puis `client_id = \"…\"` dans la source (kind = \"jamendo\") de config.toml",
    )
}

/// Une piste Jamendo = une entrée jouable (`track/<id>`), flux MP3 complet à l'ouverture.
fn track_entry(src_id: &str, t: &Value) -> Option<BrowseEntry> {
    track_entry_artist(src_id, t, None)
}

/// Idem avec un nom d'artiste de repli (pistes embarquées dans artists/tracks, albums/tracks).
fn track_entry_artist(
    src_id: &str,
    t: &Value,
    artist_fallback: Option<&str>,
) -> Option<BrowseEntry> {
    let id = get_str(t, "id")?;
    let title = get_str(t, "name").unwrap_or("Piste");
    let artist = get_str(t, "artist_name")
        .filter(|s| !s.is_empty())
        .or(artist_fallback)
        .unwrap_or("");
    let name = if artist.is_empty() {
        title.to_string()
    } else {
        format!("{artist} — {title}")
    };
    Some(BrowseEntry {
        name,
        uri: make_uri(src_id, &format!("track/{id}")),
        is_dir: false,
        size: None,
        format: None,
        is_audio: true,
    })
}

fn get_json(client_id: &str, url: &str) -> Result<Value> {
    let url = format!("{url}&client_id={}", pct(client_id));
    let resp = http()
        .get(&url)
        .send()
        .map_err(|e| AurisError::other(format!("jamendo GET {url}: {e}")))?;
    let status = resp.status();
    let body: Value = resp
        .json()
        .map_err(|e| AurisError::other(format!("jamendo GET {url} (json): {e}")))?;
    if !status.is_success() {
        return Err(AurisError::other(format!(
            "jamendo GET {url}: HTTP {status} {}",
            body.get("error").and_then(|m| m.as_str()).unwrap_or("")
        )));
    }
    if let Some(err) = body.get("error").and_then(|e| e.as_str()) {
        if !err.is_empty() {
            return Err(AurisError::other(format!("jamendo: {err}")));
        }
    }
    Ok(body)
}

fn results_of(body: &Value) -> Vec<Value> {
    // /v3.0/* -> {"headers": …, "results": [...]}
    body.get("results")
        .and_then(|d| d.as_array())
        .cloned()
        .unwrap_or_default()
}

/// Pistes embarquées dans artists/tracks ou albums/tracks : results[*]["tracks"][…].
fn embedded_tracks(body: &Value) -> Vec<Value> {
    results_of(body)
        .iter()
        .filter_map(|r| r.get("tracks").and_then(|t| t.as_array()))
        .flatten()
        .cloned()
        .collect()
}

// --- URL canoniques (testables hors réseau) — pièges #156 : pas de `order=`,
// pas de `search=` sur /tracks/, et `trackid=` (pas `id=`) pour une piste. ---

/// Racine : derniers titres publiés, sans `order=` (tout `order=` renvoie 0 résultat).
fn root_url() -> String {
    format!("{API}/tracks/?format=json&limit=50")
}

/// Lecture d'une piste : `trackid=<id>` renvoie la piste en 1er résultat, avec `audio`.
fn open_url(track_id: &str) -> String {
    format!(
        "{API}/tracks/?format=json&limit=1&trackid={}",
        pct(track_id)
    )
}

/// Recherche : namesearch sur artists et albums (search/namesearch sur /tracks/ = 0 résultat).
fn search_index_urls(q: &str) -> Vec<String> {
    vec![
        format!("{API}/artists/?format=json&limit=8&namesearch={}", pct(q)),
        format!("{API}/albums/?format=json&limit=8&namesearch={}", pct(q)),
    ]
}

/// Pistes d'un artiste (résultat = l'artiste, avec champ `tracks` embarqué).
fn artist_tracks_url(artist_id: &str) -> String {
    format!(
        "{API}/artists/tracks/?format=json&id={}&limit=10",
        pct(artist_id)
    )
}

/// Pistes d'un album (résultat = l'album, avec champ `tracks` embarqué).
fn album_tracks_url(album_id: &str) -> String {
    format!(
        "{API}/albums/tracks/?format=json&id={}&limit=10",
        pct(album_id)
    )
}

fn search_sync(src_id: &str, client_id: &str, query: &str) -> Result<Vec<BrowseEntry>> {
    let q = query.trim();
    if q.is_empty() {
        return Ok(vec![]);
    }
    let mut out: Vec<BrowseEntry> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let urls = search_index_urls(q);
    // 1) artistes correspondants -> leurs pistes embarquées
    if let Ok(body) = get_json(client_id, &urls[0]) {
        for a in results_of(&body).iter().take(5) {
            let Some(aid) = get_str(a, "id") else {
                continue;
            };
            let aname = get_str(a, "name");
            if let Ok(tb) = get_json(client_id, &artist_tracks_url(aid)) {
                for t in embedded_tracks(&tb) {
                    if let Some(id) = get_str(&t, "id") {
                        if seen.insert(id.to_string()) {
                            if let Some(e) = track_entry_artist(src_id, &t, aname) {
                                out.push(e);
                            }
                        }
                    }
                    if out.len() >= 30 {
                        return Ok(out);
                    }
                }
            }
        }
    }
    // 2) albums correspondants -> leurs pistes embarquées
    if let Ok(body) = get_json(client_id, &urls[1]) {
        for a in results_of(&body).iter().take(5) {
            let Some(alid) = get_str(a, "id") else {
                continue;
            };
            let aname = get_str(a, "artist_name");
            if let Ok(tb) = get_json(client_id, &album_tracks_url(alid)) {
                for t in embedded_tracks(&tb) {
                    if let Some(id) = get_str(&t, "id") {
                        if seen.insert(id.to_string()) {
                            if let Some(e) = track_entry_artist(src_id, &t, aname) {
                                out.push(e);
                            }
                        }
                    }
                    if out.len() >= 30 {
                        return Ok(out);
                    }
                }
            }
        }
    }
    Ok(out)
}

fn list_sync(src_id: &str, client_id: &str, rel_path: &str) -> Result<Vec<BrowseEntry>> {
    let rel = rel_path.trim_matches('/');
    match rel {
        // racine = derniers titres publiés (pas de `order=` : renvoie 0 résultat, #156)
        "" => {
            let body = get_json(client_id, &root_url())?;
            Ok(results_of(&body)
                .iter()
                .filter_map(|t| track_entry(src_id, t))
                .collect())
        }
        other => {
            if let Some(q) = other.strip_prefix("search/") {
                return search_sync(src_id, client_id, &crate::percent_decode(q));
            }
            Err(AurisError::other(format!(
                "chemin jamendo inconnu: {rel_path}"
            )))
        }
    }
}

/// Source Jamendo : populaires du mois + recherche + lecture complète (MP3, CC).
pub struct JamendoSource {
    source: Source,
    http: HttpSource,
}

impl JamendoSource {
    pub fn new(source: Source) -> Result<Self> {
        let SourceKind::Jamendo { .. } = &source.kind else {
            return Err(AurisError::other("source non jamendo"));
        };
        let http = HttpSource::new(Source {
            id: format!("{}-http", source.id),
            name: format!("{}-http", source.name),
            kind: SourceKind::Http { base_url: None },
            enabled: true,
        })?;
        Ok(JamendoSource { source, http })
    }

    fn client_id(&self) -> Result<&str> {
        match &self.source.kind {
            SourceKind::Jamendo {
                client_id: Some(id),
            } if !id.trim().is_empty() => Ok(id.trim()),
            _ => Err(missing_client_id()),
        }
    }
}

#[async_trait]
impl SourceBackend for JamendoSource {
    fn source(&self) -> &Source {
        &self.source
    }

    async fn list(&self, rel_path: &str) -> Result<Vec<BrowseEntry>> {
        let client_id = self.client_id()?.to_string();
        let src_id = self.source.id.clone();
        let rel = rel_path.to_string();
        tokio::task::spawn_blocking(move || list_sync(&src_id, &client_id, &rel))
            .await
            .map_err(|e| AurisError::other(format!("jamendo list (join): {e}")))?
    }

    async fn open(&self, rel_path: &str) -> Result<Box<dyn SeekRead>> {
        let client_id = self.client_id()?.to_string();
        let rel = rel_path.trim_matches('/').to_string();
        let track_id = rel
            .strip_prefix("track/")
            .ok_or_else(|| AurisError::InvalidUri(rel_path.to_string()))?
            .to_string();
        let want = track_id.clone();
        let body = tokio::task::spawn_blocking(move || get_json(&client_id, &open_url(&want)))
            .await
            .map_err(|e| AurisError::other(format!("jamendo open (join): {e}")))??;
        // `trackid=` renvoie la piste demandée en 1er résultat (avec champ `audio`)
        let results = results_of(&body);
        let first = results
            .iter()
            .find(|t| get_str(t, "id") == Some(track_id.as_str()))
            .or_else(|| results.first())
            .ok_or_else(|| AurisError::other(format!("jamendo: piste inconnue {rel_path}")))?;
        let audio = get_str(first, "audio")
            .ok_or_else(|| AurisError::other("jamendo: pas de flux audio pour ce titre"))?;
        Ok(Box::new(self.http.open_url(audio)?))
    }

    async fn search(&self, query: &str) -> Result<Vec<BrowseEntry>> {
        let client_id = self.client_id()?.to_string();
        let src_id = self.source.id.clone();
        let q = query.to_string();
        tokio::task::spawn_blocking(move || search_sync(&src_id, &client_id, &q))
            .await
            .map_err(|e| AurisError::other(format!("jamendo search (join): {e}")))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn track_entry_nom_artiste_titre() {
        let t = json!({"id": "1871631", "name": "Sunrise", "artist_name": "Some Artist"});
        let e = track_entry("jm", &t).unwrap();
        assert!(e.is_audio);
        assert_eq!(e.name, "Some Artist — Sunrise");
        assert_eq!(e.uri, "src://jm/track/1871631");
    }

    #[test]
    fn track_entry_sans_id_rejetee() {
        assert!(track_entry("jm", &json!({"name": "x"})).is_none());
    }

    #[test]
    fn results_of_results() {
        let body = json!({"headers": {}, "results": [{"id": "1"}, {"id": "2"}]});
        assert_eq!(results_of(&body).len(), 2);
        assert!(results_of(&json!({"error": "bad client_id"})).is_empty());
    }

    #[test]
    fn source_sans_client_id_message_clair() {
        let src = Source {
            id: "jm".into(),
            name: "Jamendo".into(),
            kind: SourceKind::Jamendo { client_id: None },
            enabled: true,
        };
        let s = JamendoSource::new(src).unwrap();
        let err = s.client_id().unwrap_err().to_string();
        assert!(err.contains("client_id manquant"), "{err}");
        assert!(err.contains("developer.jamendo.com"), "{err}");
    }

    #[test]
    fn source_kind_serde() {
        let src: Source = serde_json::from_str(
            r#"{"id":"j","name":"Jamendo","enabled":true,"kind":"jamendo","client_id":"abc123"}"#,
        )
        .unwrap();
        assert!(matches!(
            src.kind,
            SourceKind::Jamendo {
                client_id: Some(ref id)
            } if id == "abc123"
        ));
        // sans client_id -> None (rétrocompatible)
        let src2: Source =
            serde_json::from_str(r#"{"id":"j","name":"Jamendo","enabled":true,"kind":"jamendo"}"#)
                .unwrap();
        assert!(matches!(src2.kind, SourceKind::Jamendo { client_id: None }));
        let s = serde_json::to_string(&src).unwrap();
        assert!(s.contains(r#""kind":"jamendo""#), "{s}");
    }

    #[test]
    fn chemin_inconnu() {
        assert!(list_sync("jm", "cid", "nimportequoi").is_err());
    }

    // --- #156 : pièges de l'API v3.0 constatés par curl ---

    #[test]
    fn racine_sans_order() {
        // tout `order=` renvoie 0 résultat avec notre client_id
        let u = root_url();
        assert!(u.contains("/tracks/"), "{u}");
        assert!(!u.contains("order="), "{u}");
        assert!(u.contains("limit=50"), "{u}");
    }

    #[test]
    fn ouverture_avec_trackid_pas_id() {
        // `id=` renvoie 0 résultat ; `trackid=` renvoie la piste avec son champ `audio`
        let u = open_url("168");
        assert!(u.contains("trackid=168"), "{u}");
        assert!(!u.contains("&id=") && !u.contains("?id="), "{u}");
    }

    #[test]
    fn recherche_via_artists_albums_namesearch() {
        // `search=`/`namesearch=` sur /tracks/ renvoient 0 résultat
        let urls = search_index_urls("rock");
        assert_eq!(urls.len(), 2);
        assert!(
            urls[0].contains("/artists/") && urls[0].contains("namesearch=rock"),
            "{}",
            urls[0]
        );
        assert!(
            urls[1].contains("/albums/") && urls[1].contains("namesearch=rock"),
            "{}",
            urls[1]
        );
        assert!(
            artist_tracks_url("152").contains("/artists/tracks/")
                && artist_tracks_url("152").contains("id=152")
        );
        assert!(
            album_tracks_url("96").contains("/albums/tracks/")
                && album_tracks_url("96").contains("id=96")
        );
    }

    #[test]
    fn embedded_tracks_extrait_le_champ_tracks() {
        let body = json!({
            "headers": {"status": "success"},
            "results": [{"id": "152", "name": "Fish Bone Rocket", "tracks": [
                {"id": "44639", "name": "Ta Liberté", "audio": "https://…/trackid=44639"},
                {"id": "44640", "name": "Shazaam", "audio": "https://…/trackid=44640"}
            ]}]
        });
        let t = embedded_tracks(&body);
        assert_eq!(t.len(), 2);
        assert_eq!(get_str(&t[0], "id"), Some("44639"));
        // réponse sans champ tracks -> rien
        assert!(embedded_tracks(&json!({"results": [{"id": "1"}]})).is_empty());
        assert!(embedded_tracks(&json!({})).is_empty());
    }

    #[test]
    fn track_entry_artiste_de_repli() {
        // piste embarquée sans artist_name -> repli sur le nom de l'artiste parent
        let t = json!({"id": "44639", "name": "Ta Liberté", "audio": "https://…"});
        let e = track_entry_artist("jm", &t, Some("Fish Bone Rocket")).unwrap();
        assert_eq!(e.name, "Fish Bone Rocket — Ta Liberté");
        assert_eq!(e.uri, "src://jm/track/44639");
        // artist_name prioritaire sur le repli
        let t2 = json!({"id": "1", "name": "X", "artist_name": "A"});
        assert_eq!(
            track_entry_artist("jm", &t2, Some("B")).unwrap().name,
            "A — X"
        );
    }
}
