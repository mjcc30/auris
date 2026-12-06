//! Community theme catalog (#155) — fetch/cache of the theme registry
//! `index.json` and one-click install of a theme pack (download the asset,
//! verify its sha256, extract the whitelisted files into
//! `<data-dir>/themes/`).
//!
//! Registry format (`index.json`, served over HTTPS, max 1 MB):
//! ```json
//! {
//!   "version": 1,
//!   "updated_at": "2026-12-08T00:00:00Z",
//!   "themes": [
//!     {
//!       "id": "classipod-dark", "name": "Classipod Dark", "version": "1.2.0",
//!       "authors": ["Jean Dupont"], "license": "MIT", "description": "...",
//!       "preview_url": "https://…/classipod-dark.png",
//!       "asset_url": "https://…/classipod-dark.zip", "sha256": "…64 hex…"
//!     }
//!   ]
//! }
//! ```
//! `asset_url` ending in `.zip` = archive whose entries must be exactly
//! `{id}.css` (required), `{id}.json` (optional settings schema) and
//! `{id}.png` (optional preview); anything else = raw CSS written to
//! `{id}.css`. The optional `{id}.json` declares the per-theme settings
//! schema (see [`ThemePackManifest`]).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use auris_core::{AurisError, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use auris_plugins::catalog::{reqwest_fetch, HttpFetch, MAX_CATALOG_BYTES};

/// Max size of a theme asset (zip or raw CSS), 8 MB.
pub const MAX_THEME_ASSET_BYTES: u64 = 8 * 1024 * 1024;
/// Local cache validity of the theme catalog (1 h).
pub const CACHE_MAX_AGE_SECS: i64 = 3600;

/// One entry of the theme registry `index.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThemeCatalogEntry {
    /// Theme id: `[a-z0-9-]`, 1..=64 chars (file stem of the pack).
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub authors: Vec<String>,
    #[serde(default)]
    pub license: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub homepage: Option<String>,
    /// Optional remote preview image of the theme.
    #[serde(default)]
    pub preview_url: Option<String>,
    /// HTTPS URL of the asset (`.zip` archive, or raw CSS file).
    pub asset_url: String,
    /// Expected sha256 of the asset, 64 hex chars.
    pub sha256: String,
}

/// Theme registry `index.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThemeCatalog {
    pub version: u32,
    #[serde(default)]
    pub updated_at: Option<String>,
    #[serde(default)]
    pub themes: Vec<ThemeCatalogEntry>,
}

/// One setting declared by a theme pack schema (`{id}.json`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThemeSetting {
    /// Setting key, stored in `appearance.theme_settings`.
    pub key: String,
    /// Human label (French source key for the UI).
    pub label: String,
    /// Control kind: `color` | `text` | `bool` | `select`.
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub default: Option<String>,
    /// Allowed values when `kind` = `select`.
    #[serde(default)]
    pub options: Option<Vec<String>>,
}

/// Theme pack manifest / settings schema (`<data-dir>/themes/{id}.json`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThemePackManifest {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    /// Per-theme settings exposed by the pack (ex. Classipod accent).
    #[serde(default)]
    pub settings: Vec<ThemeSetting>,
}

/// Result of a theme pack install.
#[derive(Debug, Clone, Serialize)]
pub struct ThemeInstall {
    pub id: String,
    /// Local preview extracted from the pack (`{id}.png`).
    pub preview: bool,
    /// Settings schema extracted from the pack (`{id}.json`).
    pub has_settings: bool,
}

/// On-disk cache (`<data-dir>/theme-catalog.json`).
#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedCatalog {
    fetched_at: i64,
    catalog: ThemeCatalog,
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn to_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// Validates a theme id: `[a-z0-9-]`, 1..=64 chars.
pub fn valid_theme_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// Validates a catalog entry (id, https URLs, hex sha256).
pub fn validate_entry(e: &ThemeCatalogEntry) -> Result<()> {
    if !valid_theme_id(&e.id) {
        return Err(AurisError::other(format!(
            "id de thème invalide (attendu [a-z0-9-]) : {:?}",
            e.id
        )));
    }
    if !e.asset_url.starts_with("https://") {
        return Err(AurisError::other(format!(
            "asset_url non HTTPS refusée: {}",
            e.asset_url
        )));
    }
    if let Some(p) = &e.preview_url {
        if !p.starts_with("https://") {
            return Err(AurisError::other(format!(
                "preview_url non HTTPS refusée: {p}"
            )));
        }
    }
    let sha = e.sha256.trim().to_lowercase();
    if sha.len() != 64 || !sha.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(AurisError::other(format!(
            "sha256 invalide pour {}: {:?}",
            e.id, e.sha256
        )));
    }
    Ok(())
}

fn verify_sha256(bytes: &[u8], expected_hex: &str) -> Result<()> {
    let got = to_hex(&Sha256::digest(bytes));
    if got.eq_ignore_ascii_case(expected_hex.trim()) {
        Ok(())
    } else {
        Err(AurisError::other(format!(
            "sha256 invalide: attendu {}, obtenu {got}",
            expected_hex.trim()
        )))
    }
}

/// Fetches + caches the theme registry catalog. `catalog(false)` serves the
/// local cache when fresh (< 1 h); `catalog(true)` forces a re-fetch.
pub struct ThemeCatalogManager {
    cache_path: PathBuf,
    url: String,
    fetch: HttpFetch,
}

impl ThemeCatalogManager {
    pub fn new(cache_path: PathBuf, url: String) -> Self {
        let fetch: HttpFetch = Arc::new(|url| reqwest_fetch(url, MAX_CATALOG_BYTES as u64));
        Self::with_fetch(cache_path, url, fetch)
    }

    pub fn with_fetch(cache_path: PathBuf, url: String, fetch: HttpFetch) -> Self {
        ThemeCatalogManager {
            cache_path,
            url,
            fetch,
        }
    }

    /// Returns (catalog, served_from_cache, fetched_at).
    pub fn catalog(&self, refresh: bool) -> Result<(ThemeCatalog, bool, Option<i64>)> {
        if !refresh {
            if let Some(c) = self.read_cache_fresh() {
                return Ok((c.catalog, true, Some(c.fetched_at)));
            }
        }
        let bytes = (self.fetch)(&self.url)?;
        if bytes.len() > MAX_CATALOG_BYTES {
            return Err(AurisError::other(format!(
                "catalogue trop grand ({} > {MAX_CATALOG_BYTES} octets)",
                bytes.len()
            )));
        }
        let catalog: ThemeCatalog = serde_json::from_slice(&bytes)
            .map_err(|e| AurisError::other(format!("index.json invalide: {e}")))?;
        if catalog.version != 1 {
            return Err(AurisError::other(format!(
                "version de registre non supportée: {}",
                catalog.version
            )));
        }
        for e in &catalog.themes {
            validate_entry(e)?;
        }
        let fetched_at = now_secs();
        let cached = CachedCatalog {
            fetched_at,
            catalog: catalog.clone(),
        };
        if let Some(parent) = self.cache_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let txt =
            serde_json::to_string_pretty(&cached).map_err(|e| AurisError::other(e.to_string()))?;
        let _ = fs::write(&self.cache_path, txt); // cache best-effort
        Ok((catalog, false, Some(fetched_at)))
    }

    fn read_cache_fresh(&self) -> Option<CachedCatalog> {
        let txt = fs::read_to_string(&self.cache_path).ok()?;
        let c: CachedCatalog = serde_json::from_str(&txt).ok()?;
        if now_secs() - c.fetched_at < CACHE_MAX_AGE_SECS {
            Some(c)
        } else {
            None
        }
    }

    /// Finds an entry by theme id.
    pub fn find<'a>(&self, catalog: &'a ThemeCatalog, id: &str) -> Result<&'a ThemeCatalogEntry> {
        catalog
            .themes
            .iter()
            .find(|e| e.id == id)
            .ok_or_else(|| AurisError::other(format!("thème absent du catalogue: {id}")))
    }
}

/// Files a theme pack zip may contain (flat, whitelisted).
fn allowed_pack_file(id: &str, name: &str) -> bool {
    name == format!("{id}.css") || name == format!("{id}.json") || name == format!("{id}.png")
}

/// Installs a theme pack from a catalog entry (#155): download the asset,
/// verify sha256, extract the whitelisted files into `themes_dir`
/// (`{id}.css` + optional `{id}.json` schema + `{id}.png` preview).
pub fn install_theme_entry(
    themes_dir: &Path,
    entry: &ThemeCatalogEntry,
    fetch: &HttpFetch,
) -> Result<ThemeInstall> {
    validate_entry(entry)?;
    let id = entry.id.clone();
    fs::create_dir_all(themes_dir)
        .map_err(|e| AurisError::other(format!("création du dossier themes: {e}")))?;
    let css_file = themes_dir.join(format!("{id}.css"));
    if css_file.exists() {
        return Err(AurisError::other(format!("thème déjà installé: {id}")));
    }
    let bytes = fetch(&entry.asset_url)?;
    if bytes.len() as u64 > MAX_THEME_ASSET_BYTES {
        return Err(AurisError::other(format!(
            "asset trop grand ({} > {MAX_THEME_ASSET_BYTES} octets)",
            bytes.len()
        )));
    }
    verify_sha256(&bytes, &entry.sha256)?;

    let tmp = themes_dir.join(format!(".tmp-{id}"));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).map_err(|e| AurisError::other(e.to_string()))?;

    let extract_result = if entry.asset_url.to_lowercase().ends_with(".zip") {
        extract_theme_zip(&bytes, &tmp, &id)
    } else {
        // raw CSS asset
        fs::write(tmp.join(format!("{id}.css")), &bytes)
            .map_err(|e| AurisError::other(format!("écriture du thème {id}: {e}")))?;
        Ok(())
    };
    if let Err(e) = extract_result {
        let _ = fs::remove_dir_all(&tmp);
        return Err(e);
    }
    if !tmp.join(format!("{id}.css")).exists() {
        let _ = fs::remove_dir_all(&tmp);
        return Err(AurisError::other(format!(
            "pack du thème {id} sans {id}.css"
        )));
    }
    // the optional schema must be valid JSON and declare the same id
    let schema_file = tmp.join(format!("{id}.json"));
    let has_settings = if schema_file.exists() {
        let txt = fs::read_to_string(&schema_file)
            .map_err(|e| AurisError::other(format!("lecture du schéma {id}: {e}")))?;
        let m: ThemePackManifest = serde_json::from_str(&txt)
            .map_err(|e| AurisError::other(format!("schéma du thème {id} invalide: {e}")))?;
        if m.id != id {
            let _ = fs::remove_dir_all(&tmp);
            return Err(AurisError::other(format!(
                "schéma du thème {id} déclare l'id {:?}",
                m.id
            )));
        }
        true
    } else {
        false
    };
    let preview = tmp.join(format!("{id}.png")).exists();

    // move the whitelisted files into the themes dir
    for ext in ["css", "json", "png"] {
        let f = tmp.join(format!("{id}.{ext}"));
        if f.exists() {
            fs::rename(&f, themes_dir.join(format!("{id}.{ext}")))
                .map_err(|e| AurisError::other(format!("installation de {id}.{ext}: {e}")))?;
        }
    }
    let _ = fs::remove_dir_all(&tmp);
    Ok(ThemeInstall {
        id,
        preview,
        has_settings,
    })
}

/// Extracts a theme pack zip into `dst` (path-traversal rejected, file
/// names whitelisted to `{id}.css` / `{id}.json` / `{id}.png`).
fn extract_theme_zip(bytes: &[u8], dst: &Path, id: &str) -> Result<()> {
    let cursor = std::io::Cursor::new(bytes);
    let mut archive = zip::ZipArchive::new(cursor)
        .map_err(|e| AurisError::other(format!("asset zip invalide: {e}")))?;
    for i in 0..archive.len() {
        let mut f = archive
            .by_index(i)
            .map_err(|e| AurisError::other(format!("asset zip, entrée {i}: {e}")))?;
        let raw_name = f.name().map(|c| c.into_owned()).unwrap_or_default();
        let Some(rel) = f.enclosed_name() else {
            return Err(AurisError::other(format!(
                "asset zip: chemin dangereux rejeté: {raw_name:?}"
            )));
        };
        // flat whitelist: no subdirectory, only the pack's own files
        if rel.components().count() != 1 || !allowed_pack_file(id, &raw_name) {
            return Err(AurisError::other(format!(
                "asset zip: fichier non autorisé dans un pack de thème: {raw_name:?}"
            )));
        }
        if f.size() > MAX_THEME_ASSET_BYTES {
            return Err(AurisError::other(format!(
                "asset zip: {raw_name} trop grand ({} octets)",
                f.size()
            )));
        }
        if f.is_dir() {
            continue;
        }
        let out = dst.join(rel);
        let mut w = fs::File::create(&out)
            .map_err(|e| AurisError::other(format!("create {}: {e}", out.display())))?;
        std::io::copy(&mut f, &mut w)
            .map_err(|e| AurisError::other(format!("écriture {}: {e}", out.display())))?;
    }
    Ok(())
}
