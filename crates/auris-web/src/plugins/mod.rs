//! REST API of the community plugin system (#8 — spec docs/PLUGIN_SYSTEM.md).
//! Delegates to `auris_plugins::PluginHost`: list, install from a
//! local directory, enable, generic JSON-RPC call, health check.

use std::sync::Arc;

use auris_core::RwLockExt;
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    routing::{delete, get, post},
};
use serde::{Deserialize, Serialize};

use auris_plugins::{
    PluginHost, PluginInfo,
    catalog::{Catalog, CatalogManager, HttpFetch, MAX_ASSET_BYTES, reqwest_fetch},
};

use crate::{ApiResult, AppState, offload_io};

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/api/plugins", get(get_plugins))
        .route("/api/plugins/install", post(post_install))
        .route("/api/plugins/catalog", get(get_catalog))
        .route(
            "/api/plugins/{id}/install-from-catalog",
            post(post_install_from_catalog),
        )
        .route("/api/plugins/{id}/enable", post(post_enable))
        .route("/api/plugins/{id}/disable", post(post_disable))
        .route("/api/plugins/{id}", delete(delete_plugin))
        .route("/api/plugins/{id}/call", post(post_call))
        .route("/api/plugins/{id}/test", post(post_test))
}

fn host(s: &AppState) -> Arc<PluginHost> {
    s.plugins.clone()
}

pub async fn get_plugins(State(s): State<AppState>) -> ApiResult<Json<Vec<PluginInfo>>> {
    let h = host(&s);
    offload_io(move || Ok(Json(h.list()))).await
}

#[derive(Debug, Deserialize)]
pub struct InstallBody {
    pub path: String,
}

pub async fn post_install(
    State(s): State<AppState>,
    Json(body): Json<InstallBody>,
) -> ApiResult<Json<PluginInfo>> {
    let h = host(&s);
    let path = body.path.clone();
    offload_io(move || {
        let info = h.install_from_dir(std::path::Path::new(&path))?;
        Ok(Json(info))
    })
    .await
}

pub async fn post_enable(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<PluginInfo>> {
    let h = host(&s);
    offload_io(move || Ok(Json(h.set_enabled(&id, true)?))).await
}

pub async fn post_disable(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<PluginInfo>> {
    let h = host(&s);
    offload_io(move || Ok(Json(h.set_enabled(&id, false)?))).await
}

pub async fn delete_plugin(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<serde_json::Value>> {
    let h = host(&s);
    offload_io(move || {
        h.uninstall(&id)?;
        Ok(Json(serde_json::json!({ "uninstalled": id })))
    })
    .await
}

#[derive(Debug, Deserialize)]
pub struct CallBody {
    pub method: String,
    #[serde(default)]
    pub params: serde_json::Value,
}

pub async fn post_call(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<CallBody>,
) -> ApiResult<Json<serde_json::Value>> {
    let h = host(&s);
    offload_io(move || Ok(Json(h.call(&id, &body.method, body.params)?))).await
}

pub async fn post_test(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<serde_json::Value>> {
    let h = host(&s);
    offload_io(move || Ok(Json(h.test(&id)?))).await
}

// ---------- community catalog (#154) ----------

#[derive(Debug, Deserialize)]
pub struct CatalogQuery {
    /// Force re-fetch of the registry (otherwise local cache < 1 h is served).
    #[serde(default)]
    pub refresh: bool,
}

/// `GET /api/plugins/catalog` response: the registry index + cache metadata.
#[derive(Debug, Serialize)]
pub struct CatalogResponse {
    pub registry_url: String,
    pub cached: bool,
    pub fetched_at: Option<i64>,
    #[serde(flatten)]
    pub catalog: Catalog,
}

fn registry_url(s: &AppState) -> String {
    s.settings.read_or_recover().plugins.registry_url.clone()
}

fn catalog_manager(s: &AppState) -> (CatalogManager, String) {
    let url = registry_url(s);
    let cache_path = s.data_dir.join("plugin-catalog.json");
    let mgr = match &s.plugin_fetch {
        Some(f) => CatalogManager::with_fetch(cache_path, url.clone(), f.clone()),
        None => CatalogManager::new(cache_path, url.clone()),
    };
    (mgr, url)
}

fn asset_fetch(s: &AppState) -> HttpFetch {
    match &s.plugin_fetch {
        Some(f) => f.clone(),
        None => Arc::new(|url| reqwest_fetch(url, MAX_ASSET_BYTES)),
    }
}

/// `GET /api/plugins/catalog?refresh=1` — proxied/cached community registry.
pub async fn get_catalog(
    State(s): State<AppState>,
    Query(q): Query<CatalogQuery>,
) -> ApiResult<Json<CatalogResponse>> {
    offload_io(move || {
        let (mgr, url) = catalog_manager(&s);
        let (catalog, cached, fetched_at) = mgr.catalog(q.refresh)?;
        Ok(Json(CatalogResponse {
            registry_url: url,
            cached,
            fetched_at,
            catalog,
        }))
    })
    .await
}

/// `POST /api/plugins/{id}/install-from-catalog` — download + sha256 verify +
/// install from the registry entry, then enable the plugin.
pub async fn post_install_from_catalog(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<PluginInfo>> {
    let h = host(&s);
    let fetch = asset_fetch(&s);
    offload_io(move || {
        let (mgr, _url) = catalog_manager(&s);
        let (catalog, _cached, _at) = mgr.catalog(false)?;
        let entry = mgr.find(&catalog, &id)?.clone();
        let _info = h.install_catalog_entry(&entry, &fetch)?;
        let info = h.set_enabled(&id, true)?;
        Ok(Json(info))
    })
    .await
}

#[cfg(test)]
mod tests;
