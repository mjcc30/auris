//! Community plugin catalog (#154) — fetch/cache of the registry
//! `index.json` and one-click install from a catalog entry (download the
//! asset, verify its sha256, extract it into `<data-dir>/plugins/<id>`).
//!
//! Registry format (`index.json`, served over HTTPS, max 1 MB):
//! ```json
//! {
//!   "version": 1,
//!   "updated_at": "2026-12-08T00:00:00Z",
//!   "plugins": [
//!     {
//!       "id": "qobuz", "name": "Qobuz", "version": "0.2.1",
//!       "category": "source", "authors": ["Jean Dupont"],
//!       "license": "AGPL-3.0-only", "description": "...",
//!       "asset_url": "https://…/plugin.zip", "sha256": "…64 hex…",
//!       "bin": "auris-plugin-qobuz"
//!     }
//!   ]
//! }
//! ```
//! `asset_url` ending in `.zip` = archive extracted as the plugin dir;
//! anything else = raw binary written to `<id>/<bin>`.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use auris_core::{AurisError, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{safe_component, safe_rel_path, ManifestPlugin, PluginHost, PluginInfo};

/// Max size of the registry `index.json` (1 MB).
pub const MAX_CATALOG_BYTES: usize = 1024 * 1024;
/// Max size of a plugin asset (binary or zip), 256 MB.
pub const MAX_ASSET_BYTES: u64 = 256 * 1024 * 1024;
/// HTTP timeout for catalog fetch and asset download.
pub const FETCH_TIMEOUT: Duration = Duration::from_secs(15);
/// Local cache validity of the catalog (1 h).
pub const CACHE_MAX_AGE_SECS: i64 = 3600;

/// Injectable HTTP GET returning raw bytes. Default: [`reqwest_fetch`].
pub type HttpFetch = Arc<dyn Fn(&str) -> Result<Vec<u8>> + Send + Sync>;

/// Default fetcher: HTTPS GET with timeout and size cap (real network).
pub fn reqwest_fetch(url: &str, max_bytes: u64) -> Result<Vec<u8>> {
    if !url.starts_with("https://") {
        return Err(AurisError::other(format!("URL non HTTPS refusée: {url}")));
    }
    let client = reqwest::blocking::Client::builder()
        .timeout(FETCH_TIMEOUT)
        .build()
        .map_err(|e| AurisError::other(format!("http client: {e}")))?;
    let resp = client
        .get(url)
        .send()
        .map_err(|e| AurisError::other(format!("GET {url}: {e}")))?;
    if !resp.status().is_success() {
        return Err(AurisError::other(format!(
            "GET {url}: HTTP {}",
            resp.status()
        )));
    }
    let mut buf = Vec::new();
    resp.take(max_bytes + 1)
        .read_to_end(&mut buf)
        .map_err(|e| AurisError::other(format!("lecture {url}: {e}")))?;
    if buf.len() as u64 > max_bytes {
        return Err(AurisError::other(format!(
            "réponse trop grande ({} > {max_bytes} octets): {url}",
            buf.len()
        )));
    }
    Ok(buf)
}

/// One entry of the registry `index.json`: manifest fields + install info.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CatalogEntry {
    #[serde(flatten)]
    pub plugin: ManifestPlugin,
    /// HTTPS URL of the asset (`.zip` archive, or raw binary).
    pub asset_url: String,
    /// Expected sha256 of the asset, 64 hex chars.
    pub sha256: String,
    /// Binary launched by the core, relative to the plugin dir.
    pub bin: String,
    /// Optional URL of the standalone `auris-plugin.toml`.
    #[serde(default)]
    pub manifest_url: Option<String>,
}

/// Registry `index.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Catalog {
    pub version: u32,
    #[serde(default)]
    pub updated_at: Option<String>,
    #[serde(default)]
    pub plugins: Vec<CatalogEntry>,
}

/// On-disk cache (`<data-dir>/plugin-catalog.json`).
#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedCatalog {
    fetched_at: i64,
    catalog: Catalog,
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

/// Validates a catalog entry (id, bin, https asset, hex sha256).
pub fn validate_entry(e: &CatalogEntry) -> Result<()> {
    safe_component(&e.plugin.id)?;
    safe_rel_path(&e.bin)?;
    if !e.asset_url.starts_with("https://") {
        return Err(AurisError::other(format!(
            "asset_url non HTTPS refusée: {}",
            e.asset_url
        )));
    }
    let sha = e.sha256.trim().to_lowercase();
    if sha.len() != 64 || !sha.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(AurisError::other(format!(
            "sha256 invalide pour {}: {:?}",
            e.plugin.id, e.sha256
        )));
    }
    Ok(())
}

/// Fetches + caches the registry catalog. `catalog(false)` serves the local
/// cache when fresh (< 1 h); `catalog(true)` forces a re-fetch.
pub struct CatalogManager {
    cache_path: PathBuf,
    url: String,
    fetch: HttpFetch,
}

impl CatalogManager {
    pub fn new(cache_path: PathBuf, url: String) -> Self {
        let fetch: HttpFetch = Arc::new(|url| reqwest_fetch(url, MAX_CATALOG_BYTES as u64));
        Self::with_fetch(cache_path, url, fetch)
    }

    pub fn with_fetch(cache_path: PathBuf, url: String, fetch: HttpFetch) -> Self {
        CatalogManager {
            cache_path,
            url,
            fetch,
        }
    }

    /// Returns (catalog, served_from_cache, fetched_at).
    pub fn catalog(&self, refresh: bool) -> Result<(Catalog, bool, Option<i64>)> {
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
        let catalog: Catalog = serde_json::from_slice(&bytes)
            .map_err(|e| AurisError::other(format!("index.json invalide: {e}")))?;
        if catalog.version != 1 {
            return Err(AurisError::other(format!(
                "version de registre non supportée: {}",
                catalog.version
            )));
        }
        for e in &catalog.plugins {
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

    /// Finds an entry by plugin id.
    pub fn find<'a>(&self, catalog: &'a Catalog, id: &str) -> Result<&'a CatalogEntry> {
        catalog
            .plugins
            .iter()
            .find(|e| e.plugin.id == id)
            .ok_or_else(|| AurisError::other(format!("plugin absent du catalogue: {id}")))
    }
}

impl PluginHost {
    /// Installs a plugin from a catalog entry (#154): download the asset,
    /// verify sha256, extract into `plugins/<id>`, check the manifest, chmod.
    pub fn install_catalog_entry(
        &self,
        entry: &CatalogEntry,
        fetch: &HttpFetch,
    ) -> Result<PluginInfo> {
        validate_entry(entry)?;
        let id = entry.plugin.id.clone();
        if self.list().iter().any(|p| p.plugin.id == id) {
            return Err(AurisError::other(format!("plugin déjà installé: {id}")));
        }
        let bytes = fetch(&entry.asset_url)?;
        if bytes.len() as u64 > MAX_ASSET_BYTES {
            return Err(AurisError::other(format!(
                "asset trop grand ({} > {MAX_ASSET_BYTES} octets)",
                bytes.len()
            )));
        }
        verify_sha256(&bytes, &entry.sha256)?;

        fs::create_dir_all(&self.plugins_dir)
            .map_err(|e| AurisError::other(format!("create plugins dir: {e}")))?;
        let dst = self.plugins_dir.join(&id);
        if dst.exists() {
            return Err(AurisError::other(format!("plugin déjà installé: {id}")));
        }
        let tmp = self.plugins_dir.join(format!(".tmp-{id}"));
        let _ = fs::remove_dir_all(&tmp);

        let extract_result = if entry.asset_url.to_lowercase().ends_with(".zip") {
            extract_zip(&bytes, &tmp)
        } else {
            write_raw_asset(&bytes, &tmp, &entry.bin)
                .and_then(|()| write_manifest_from_entry(&tmp, entry))
        };
        if let Err(e) = extract_result {
            let _ = fs::remove_dir_all(&tmp);
            return Err(e);
        }

        // The extracted manifest must match the catalog entry.
        let manifest_check = (|| -> Result<()> {
            let m = PluginHost::read_manifest(&tmp)?;
            if m.plugin.id != id {
                return Err(AurisError::other(format!(
                    "manifest du plugin {id} déclare l'id {:?}",
                    m.plugin.id
                )));
            }
            match &m.install {
                Some(i) if i.bin == entry.bin => Ok(()),
                _ => Err(AurisError::other(format!(
                    "manifest [install].bin ne correspond pas au catalogue ({id})"
                ))),
            }
        })();
        if let Err(e) = manifest_check {
            let _ = fs::remove_dir_all(&tmp);
            return Err(e);
        }

        fs::rename(&tmp, &dst).map_err(|e| AurisError::other(format!("rename plugin dir: {e}")))?;
        let bin = dst.join(&entry.bin);
        if !bin.exists() {
            let _ = fs::remove_dir_all(&dst);
            return Err(AurisError::other(format!(
                "binaire du plugin introuvable après extraction: {}",
                bin.display()
            )));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&bin, fs::Permissions::from_mode(0o755));
        }
        self.list()
            .into_iter()
            .find(|p| p.plugin.id == id)
            .ok_or_else(|| AurisError::other("plugin non listé après installation"))
    }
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

/// Extracts a zip asset into `dst` (path-traversal rejected, size capped).
fn extract_zip(bytes: &[u8], dst: &Path) -> Result<()> {
    let cursor = std::io::Cursor::new(bytes);
    let mut archive = zip::ZipArchive::new(cursor)
        .map_err(|e| AurisError::other(format!("asset zip invalide: {e}")))?;
    fs::create_dir_all(dst).map_err(|e| AurisError::other(e.to_string()))?;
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
        if f.size() > MAX_ASSET_BYTES {
            return Err(AurisError::other(format!(
                "asset zip: {raw_name} trop grand ({} octets)",
                f.size()
            )));
        }
        let out = dst.join(rel);
        if f.is_dir() {
            fs::create_dir_all(&out).map_err(|e| AurisError::other(e.to_string()))?;
        } else {
            if let Some(parent) = out.parent() {
                fs::create_dir_all(parent).map_err(|e| AurisError::other(e.to_string()))?;
            }
            let mut w = fs::File::create(&out)
                .map_err(|e| AurisError::other(format!("create {}: {e}", out.display())))?;
            std::io::copy(&mut f, &mut w)
                .map_err(|e| AurisError::other(format!("écriture {}: {e}", out.display())))?;
        }
    }
    Ok(())
}

/// Raw binary asset: written to `<dst>/<bin>`.
fn write_raw_asset(bytes: &[u8], dst: &Path, bin: &str) -> Result<()> {
    safe_rel_path(bin)?;
    let out = dst.join(bin);
    if let Some(parent) = out.parent() {
        fs::create_dir_all(parent).map_err(|e| AurisError::other(e.to_string()))?;
    }
    fs::write(&out, bytes)
        .map_err(|e| AurisError::other(format!("écriture {}: {e}", out.display())))
}

/// Generates `auris-plugin.toml` in `dir` from a catalog entry (used for raw
/// binary assets, which carry no manifest of their own).
fn write_manifest_from_entry(dir: &Path, entry: &CatalogEntry) -> Result<()> {
    let manifest = crate::PluginManifest {
        plugin: entry.plugin.clone(),
        install: Some(crate::ManifestInstall {
            asset_url: Some(entry.asset_url.clone()),
            sha256: Some(entry.sha256.clone()),
            bin: entry.bin.clone(),
        }),
        config_schema: None,
    };
    let txt = toml::to_string_pretty(&manifest)
        .map_err(|e| AurisError::other(format!("manifest toml: {e}")))?;
    fs::write(dir.join("auris-plugin.toml"), txt)
        .map_err(|e| AurisError::other(format!("écriture manifest: {e}")))
}

#[cfg(test)]
mod tests;
