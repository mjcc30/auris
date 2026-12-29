//! UI packs: CSS themes and language packs.
//!
//! A pack = a single file dropped by the user or the community:
//! - themes: `<data-dir>/themes/{id}.css` (id in `[a-z0-9-]`); packs
//!   embedded in the UI (`ui/dist/themes/*.css`) serve as fallback.
//! - locales: `<data-dir>/locales/{lang}.json` (`{ "FR key": "translation" }`);
//!   fallback to the embedded packs (`ui/dist/locales/*.json`).
//!
//! Listed via `GET /api/packs`, served via `/api/packs/theme/{file}` and
//! `/api/packs/locale/{file}` (sanitized file names: no `..` and no
//! path separator).

pub mod catalog;
#[cfg(test)]
mod tests;

use std::path::PathBuf;

use axum::{
    Json,
    extract::{Path as AxumPath, Query, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};

use crate::{ApiError, ApiResult, AppState, page_routes::UiAssets};
use auris_core::{AurisError, RwLockExt};

mod routes;
pub(crate) use routes::router;

/// Pack entry exposed to the UI.
#[derive(Debug, Serialize)]
pub struct PackEntry {
    pub id: String,
    pub name: String,
    pub builtin: bool,
    /// Local preview extracted from a catalog pack (`themes/{id}.png`), #155.
    pub preview: bool,
    /// Settings schema shipped by the pack (`themes/{id}.json`), #155.
    pub has_settings: bool,
}

/// Response of `GET /api/packs`.
#[derive(Debug, Serialize)]
pub struct Packs {
    pub themes: Vec<PackEntry>,
    pub locales: Vec<PackEntry>,
}

/// Reserved built-in themes (managed by `data-theme`, not by a CSS file).
const RESERVED_THEMES: &[(&str, &str)] = &[
    ("dark", "Sombre"),
    ("light", "Clair"),
    ("system", "Système"),
];

/// Languages embedded in the UI (embedded locale packs are served
/// from `ui/dist/locales/`).
const BUILTIN_LOCALES: &[(&str, &str)] = &[("fr", "Français"), ("en", "English")];

/// Sanitizes a pack file name: `[a-z0-9-]` (+ uppercase if `upper`,
/// for locale codes like `pt-BR`) + extension, no path separator.
fn safe_stem(file: &str, ext: &str, upper: bool) -> Option<String> {
    let stem = file.strip_suffix(ext)?;
    if stem.is_empty()
        || stem.len() > 64
        || !stem.chars().all(|c| {
            c.is_ascii_lowercase()
                || c.is_ascii_digit()
                || c == '-'
                || (upper && c.is_ascii_uppercase())
        })
    {
        return None;
    }
    Some(stem.to_string())
}

fn list_custom(dir: PathBuf, ext: &str, upper: bool) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if let Some(stem) = safe_stem(&name, ext, upper) {
                out.push((stem, name));
            }
        }
    }
    out.sort();
    out
}

/// `GET /api/packs` — lists available themes and languages (built-in + community).
pub async fn get_packs(State(s): State<AppState>) -> Json<Packs> {
    let themes_dir = s.data_dir.join("themes");
    let locales_dir = s.data_dir.join("locales");
    let (custom_themes, custom_locales, theme_assets) = crate::offload_io(move || {
        let previews = list_custom(themes_dir.clone(), ".png", false)
            .into_iter()
            .map(|(stem, _)| stem)
            .collect::<std::collections::HashSet<_>>();
        let schemas = list_custom(themes_dir.clone(), ".json", false)
            .into_iter()
            .map(|(stem, _)| stem)
            .collect::<std::collections::HashSet<_>>();
        Ok::<_, auris_core::AurisError>((
            list_custom(themes_dir, ".css", false),
            list_custom(locales_dir, ".json", true),
            (previews, schemas),
        ))
    })
    .await
    .unwrap_or_default();

    // UI-embedded theme packs (ui/dist/themes/*.css)
    let mut builtin_theme_files: Vec<String> = Vec::new();
    for f in UiAssets::iter() {
        if let Some(rest) = f.strip_prefix("themes/")
            && let Some(stem) = safe_stem(rest, ".css", false)
        {
            builtin_theme_files.push(stem);
        }
    }
    builtin_theme_files.sort();

    let mut themes: Vec<PackEntry> = RESERVED_THEMES
        .iter()
        .map(|(id, name)| PackEntry {
            id: id.to_string(),
            name: name.to_string(),
            builtin: true,
            preview: false,
            has_settings: false,
        })
        .collect();
    for stem in builtin_theme_files {
        themes.push(PackEntry {
            id: stem.clone(),
            name: stem,
            builtin: true,
            preview: false,
            has_settings: false,
        });
    }
    let (previews, schemas) = theme_assets;
    for (stem, _file) in custom_themes {
        themes.push(PackEntry {
            preview: previews.contains(&stem),
            has_settings: schemas.contains(&stem),
            id: stem.clone(),
            name: stem,
            builtin: false,
        });
    }

    let mut locales: Vec<PackEntry> = BUILTIN_LOCALES
        .iter()
        .map(|(id, name)| PackEntry {
            id: id.to_string(),
            name: name.to_string(),
            builtin: true,
            preview: false,
            has_settings: false,
        })
        .collect();
    for (stem, _file) in custom_locales {
        locales.push(PackEntry {
            id: stem.clone(),
            name: stem,
            builtin: false,
            preview: false,
            has_settings: false,
        });
    }

    Json(Packs { themes, locales })
}

/// Serves a pack file: first `<data-dir>/<kind>/`, then embedded in the UI.
fn serve_pack(
    data_dir: &std::path::Path,
    kind: &str,
    file: &str,
    ext: &str,
    upper: bool,
    mime: &str,
) -> Response {
    if safe_stem(file, ext, upper).is_none() {
        return (StatusCode::BAD_REQUEST, "nom de pack invalide").into_response();
    }
    // community pack from the data-dir
    let p = data_dir.join(kind).join(file);
    if let Ok(bytes) = std::fs::read(&p) {
        return (StatusCode::OK, [(header::CONTENT_TYPE, mime)], bytes).into_response();
    }
    // pack embedded in the binary (ui/dist/<kind>/<file>)
    let embedded = format!("{kind}/{file}");
    if let Some(f) = UiAssets::get(&embedded) {
        return (
            StatusCode::OK,
            [(header::CONTENT_TYPE, mime)],
            f.data.into_owned(),
        )
            .into_response();
    }
    (StatusCode::NOT_FOUND, "pack introuvable").into_response()
}

/// `GET /api/packs/theme/{file}.css` — CSS theme (community or embedded).
pub async fn get_theme_css(
    State(s): State<AppState>,
    AxumPath(file): AxumPath<String>,
) -> Response {
    let file = if file.ends_with(".css") {
        file
    } else {
        format!("{file}.css")
    };
    serve_pack(
        &s.data_dir,
        "themes",
        &file,
        ".css",
        false,
        "text/css; charset=utf-8",
    )
}

/// `GET /api/packs/locale/{file}.json` — JSON locale pack (community or embedded).
pub async fn get_locale_json(
    State(s): State<AppState>,
    AxumPath(file): AxumPath<String>,
) -> Response {
    let file = if file.ends_with(".json") {
        file
    } else {
        format!("{file}.json")
    };
    serve_pack(
        &s.data_dir,
        "locales",
        &file,
        ".json",
        true,
        "application/json; charset=utf-8",
    )
}

// ---------- community pack creation / deletion (#41) ----------

/// Max size of an uploaded pack: 256 KiB.
const MAX_PACK_BYTES: usize = 256 * 1024;

/// Validates a community pack id: `[a-z0-9-]` (uppercase allowed for
/// locale codes), 1..=64 chars, and not a reserved/embedded id.
fn valid_custom_id(id: &str, upper: bool, reserved: &[&str], builtin: &[String]) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id.chars().all(|c| {
            c.is_ascii_lowercase()
                || c.is_ascii_digit()
                || c == '-'
                || (upper && c.is_ascii_uppercase())
        })
        && !reserved.contains(&id)
        && !builtin.iter().any(|b| b == id)
}

/// Locale pack bounds: max entries, key and value sizes.
const MAX_LOCALE_ENTRIES: usize = 10_000;
const MAX_LOCALE_KEY: usize = 512;
const MAX_LOCALE_VALUE: usize = 8 * 1024;

/// Validates a parsed locale pack (code-scanning #18): bounded entry count,
/// bounded key/value sizes, no control characters (values may keep \n and \t).
fn validate_locale_pack(pack: &std::collections::BTreeMap<String, String>) -> Result<(), String> {
    if pack.is_empty() {
        return Err("pack de langue vide".into());
    }
    if pack.len() > MAX_LOCALE_ENTRIES {
        return Err(format!(
            "trop de cles ({} > {MAX_LOCALE_ENTRIES})",
            pack.len()
        ));
    }
    for (k, v) in pack {
        if k.len() > MAX_LOCALE_KEY {
            return Err(format!(
                "cle trop longue ({} o > {MAX_LOCALE_KEY} o)",
                k.len()
            ));
        }
        if k.chars().any(|c| c.is_control()) {
            return Err("cle avec caractere de controle".into());
        }
        if v.len() > MAX_LOCALE_VALUE {
            return Err(format!(
                "traduction trop longue ({} o > {MAX_LOCALE_VALUE} o)",
                v.len()
            ));
        }
        if v.chars().any(|c| c.is_control() && c != '\n' && c != '\t') {
            return Err("traduction avec caractere de controle".into());
        }
    }
    Ok(())
}

/// Ids of themes embedded in the UI (ui/dist/themes/*.css).
fn builtin_theme_ids() -> Vec<String> {
    UiAssets::iter()
        .filter_map(|f| {
            f.strip_prefix("themes/")
                .and_then(|r| safe_stem(r, ".css", false))
        })
        .collect()
}

/// `POST /api/packs/theme/{id}` — registers a community CSS theme
/// (`<data-dir>/themes/{id}.css`). Body = raw CSS.
pub async fn post_theme(
    State(s): State<AppState>,
    AxumPath(id): AxumPath<String>,
    body: String,
) -> ApiResult<Json<PackEntry>> {
    let reserved: Vec<&str> = RESERVED_THEMES.iter().map(|(id, _)| *id).collect();
    if !valid_custom_id(&id, false, &reserved, &builtin_theme_ids()) {
        return Err(auris_core::AurisError::InvalidUri(format!(
            "id de thème invalide (attendu [a-z0-9-], non réservé) : {id}"
        ))
        .into());
    }
    if body.len() > MAX_PACK_BYTES {
        return Err(auris_core::AurisError::other(format!(
            "thème trop volumineux ({} o > {MAX_PACK_BYTES} o)",
            body.len()
        ))
        .into());
    }
    let dir = s.data_dir.join("themes");
    let file = format!("{id}.css");
    let name = file.clone();
    crate::offload_io(move || {
        std::fs::create_dir_all(&dir).map_err(|e| {
            auris_core::AurisError::other(format!("création de {}: {e}", dir.display()))
        })?;
        std::fs::write(dir.join(&file), &body)
            .map_err(|e| auris_core::AurisError::other(format!("écriture du thème {file}: {e}")))?;
        Ok(())
    })
    .await?;
    Ok(Json(PackEntry {
        id,
        name,
        builtin: false,
        preview: false,
        has_settings: false,
    }))
}

/// `DELETE /api/packs/theme/{id}` — deletes a community theme
/// (reserved/embedded themes are protected).
pub async fn delete_theme(
    State(s): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<StatusCode> {
    let reserved: Vec<&str> = RESERVED_THEMES.iter().map(|(id, _)| *id).collect();
    if !valid_custom_id(&id, false, &reserved, &builtin_theme_ids()) {
        return Err(auris_core::AurisError::InvalidUri(format!(
            "id de thème invalide ou protégé : {id}"
        ))
        .into());
    }
    let dir = s.data_dir.join("themes");
    let file = format!("{id}.css");
    let existed = crate::offload_io(move || {
        let p = dir.join(&file);
        match std::fs::remove_file(&p) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(auris_core::AurisError::other(format!(
                "suppression de {}: {e}",
                p.display()
            ))),
        }
    })
    .await?;
    if existed {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(auris_core::AurisError::other(format!("thème communautaire introuvable : {id}")).into())
    }
}

/// `POST /api/packs/locale/{lang}` — registers a community locale pack
/// (`<data-dir>/locales/{lang}.json`). Body = JSON `{ "FR key": "translation" }`.
pub async fn post_locale(
    State(s): State<AppState>,
    AxumPath(lang): AxumPath<String>,
    body: String,
) -> ApiResult<Json<PackEntry>> {
    let builtin: Vec<String> = BUILTIN_LOCALES
        .iter()
        .map(|(id, _)| id.to_string())
        .collect();
    if !valid_custom_id(&lang, true, &[], &builtin) {
        return Err(auris_core::AurisError::InvalidUri(format!(
            "code langue invalide (attendu ex. en, pt-BR, non intégré) : {lang}"
        ))
        .into());
    }
    if body.len() > MAX_PACK_BYTES {
        return Err(auris_core::AurisError::other(format!(
            "pack de langue trop volumineux ({} o > {MAX_PACK_BYTES} o)",
            body.len()
        ))
        .into());
    }
    // validation: the body must be a JSON object string -> string
    let parsed: std::collections::BTreeMap<String, String> =
        serde_json::from_str(&body).map_err(|e| {
            auris_core::AurisError::InvalidUri(format!(
                "pack de langue invalide (JSON objet {{\"clé\": \"traduction\"}} attendu) : {e}"
            ))
        })?;
    validate_locale_pack(&parsed).map_err(auris_core::AurisError::InvalidUri)?;
    let dir = s.data_dir.join("locales");
    let file = format!("{lang}.json");
    let name = file.clone();
    let pretty = serde_json::to_string_pretty(&parsed).unwrap_or(body);
    crate::offload_io(move || {
        std::fs::create_dir_all(&dir).map_err(|e| {
            auris_core::AurisError::other(format!("création de {}: {e}", dir.display()))
        })?;
        std::fs::write(dir.join(&file), pretty)
            .map_err(|e| auris_core::AurisError::other(format!("écriture de {file}: {e}")))?;
        Ok(())
    })
    .await?;
    Ok(Json(PackEntry {
        id: lang,
        name,
        builtin: false,
        preview: false,
        has_settings: false,
    }))
}

/// `DELETE /api/packs/locale/{lang}` — deletes a community locale pack
/// (embedded fr/en languages are protected).
pub async fn delete_locale(
    State(s): State<AppState>,
    AxumPath(lang): AxumPath<String>,
) -> ApiResult<StatusCode> {
    let builtin: Vec<String> = BUILTIN_LOCALES
        .iter()
        .map(|(id, _)| id.to_string())
        .collect();
    if !valid_custom_id(&lang, true, &[], &builtin) {
        return Err(auris_core::AurisError::InvalidUri(format!(
            "code langue invalide ou protégé : {lang}"
        ))
        .into());
    }
    let dir = s.data_dir.join("locales");
    let file = format!("{lang}.json");
    let existed = crate::offload_io(move || {
        let p = dir.join(&file);
        match std::fs::remove_file(&p) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(auris_core::AurisError::other(format!(
                "suppression de {}: {e}",
                p.display()
            ))),
        }
    })
    .await?;
    if existed {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(auris_core::AurisError::other(format!("pack de langue introuvable : {lang}")).into())
    }
}

// ---------- theme pack assets + community theme catalog (#155) ----------

/// `GET /api/packs/theme-asset/{file}` — serves a theme pack asset
/// (`{id}.png` preview or `{id}.json` settings schema) from
/// `<data-dir>/themes/` (installed from the community catalog).
pub async fn get_theme_asset(
    State(s): State<AppState>,
    AxumPath(file): AxumPath<String>,
) -> Response {
    if file.ends_with(".png") {
        return serve_pack(&s.data_dir, "themes", &file, ".png", false, "image/png");
    }
    if file.ends_with(".json") {
        return serve_pack(
            &s.data_dir,
            "themes",
            &file,
            ".json",
            false,
            "application/json; charset=utf-8",
        );
    }
    (
        StatusCode::BAD_REQUEST,
        "asset de thème attendu: {id}.png ou {id}.json",
    )
        .into_response()
}

#[derive(Debug, Deserialize)]
pub struct ThemeCatalogQuery {
    /// Force re-fetch of the registry (otherwise local cache < 1 h is served).
    #[serde(default)]
    pub refresh: bool,
}

/// `GET /api/themes/catalog` response: the theme registry index + cache metadata.
#[derive(Debug, Serialize)]
pub struct ThemeCatalogResponse {
    pub registry_url: String,
    pub cached: bool,
    pub fetched_at: Option<i64>,
    #[serde(flatten)]
    pub catalog: catalog::ThemeCatalog,
}

fn theme_catalog_manager(s: &AppState) -> (catalog::ThemeCatalogManager, String) {
    let url = s.settings.read_or_recover().themes.registry_url.clone();
    let cache_path = s.data_dir.join("theme-catalog.json");
    let mgr = match &s.theme_fetch {
        Some(f) => catalog::ThemeCatalogManager::with_fetch(cache_path, url.clone(), f.clone()),
        None => catalog::ThemeCatalogManager::new(cache_path, url.clone()),
    };
    (mgr, url)
}

/// `GET /api/themes/catalog?refresh=1` — proxied/cached community theme registry.
pub async fn get_theme_catalog(
    State(s): State<AppState>,
    Query(q): Query<ThemeCatalogQuery>,
) -> ApiResult<Json<ThemeCatalogResponse>> {
    crate::offload_io(move || {
        let (mgr, url) = theme_catalog_manager(&s);
        let (catalog, cached, fetched_at) = mgr.catalog(q.refresh)?;
        Ok(Json(ThemeCatalogResponse {
            registry_url: url,
            cached,
            fetched_at,
            catalog,
        }))
    })
    .await
}

/// Response of `POST /api/themes/{id}/install-from-catalog`.
#[derive(Debug, Serialize)]
pub struct ThemeInstallResponse {
    pub pack: PackEntry,
    /// The theme was installed AND activated (appearance.theme), one click.
    pub activated: bool,
}

/// `POST /api/themes/{id}/install-from-catalog` — download + sha256 verify +
/// install the theme pack from the registry entry, then activate it
/// (`appearance.theme = id`, persisted to config.toml).
pub async fn post_install_theme_from_catalog(
    State(s): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<ThemeInstallResponse>> {
    let fetch: auris_plugins::catalog::HttpFetch = match &s.theme_fetch {
        Some(f) => f.clone(),
        None => std::sync::Arc::new(|url: &str| {
            auris_plugins::catalog::reqwest_fetch(url, catalog::MAX_THEME_ASSET_BYTES)
        }),
    };
    let (mgr, _url) = theme_catalog_manager(&s);
    let themes_dir = s.data_dir.join("themes");
    let install = crate::offload_io(move || {
        let (catalog, _cached, _at) = mgr.catalog(false)?;
        let entry = mgr.find(&catalog, &id)?.clone();
        catalog::install_theme_entry(&themes_dir, &entry, &fetch)
    })
    .await?;
    // activate the theme + persist (one-click install/activate)
    {
        let mut w = s.settings.write_or_recover();
        w.appearance.theme = install.id.clone();
        if let Err(e) = w.validate() {
            return Err(ApiError(AurisError::other(format!(
                "réglages invalides: {e}"
            ))));
        }
    }
    s.persist_settings();
    Ok(Json(ThemeInstallResponse {
        pack: PackEntry {
            name: install.id.clone(),
            id: install.id,
            builtin: false,
            preview: install.preview,
            has_settings: install.has_settings,
        },
        activated: true,
    }))
}
