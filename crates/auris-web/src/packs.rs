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

use std::path::PathBuf;

use axum::{
    extract::{Path as AxumPath, State},
    http::{header, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::Serialize;

use crate::{ApiResult, AppState, UiAssets};

/// Pack entry exposed to the UI.
#[derive(Debug, Serialize)]
pub struct PackEntry {
    pub id: String,
    pub name: String,
    pub builtin: bool,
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
    let (custom_themes, custom_locales) = crate::offload_io(move || {
        Ok::<_, auris_core::AurisError>((
            list_custom(themes_dir, ".css", false),
            list_custom(locales_dir, ".json", true),
        ))
    })
    .await
    .unwrap_or_default();

    // UI-embedded theme packs (ui/dist/themes/*.css)
    let mut builtin_theme_files: Vec<String> = Vec::new();
    for f in UiAssets::iter() {
        if let Some(rest) = f.strip_prefix("themes/") {
            if let Some(stem) = safe_stem(rest, ".css", false) {
                builtin_theme_files.push(stem);
            }
        }
    }
    builtin_theme_files.sort();

    let mut themes: Vec<PackEntry> = RESERVED_THEMES
        .iter()
        .map(|(id, name)| PackEntry {
            id: id.to_string(),
            name: name.to_string(),
            builtin: true,
        })
        .collect();
    for stem in builtin_theme_files {
        themes.push(PackEntry {
            id: stem.clone(),
            name: stem,
            builtin: true,
        });
    }
    for (stem, _file) in custom_themes {
        themes.push(PackEntry {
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
        })
        .collect();
    for (stem, _file) in custom_locales {
        locales.push(PackEntry {
            id: stem.clone(),
            name: stem,
            builtin: false,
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
    if parsed.is_empty() {
        return Err(auris_core::AurisError::InvalidUri("pack de langue vide".into()).into());
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_stem_accepte_les_ids_de_packs() {
        assert_eq!(
            safe_stem("classipod.css", ".css", false),
            Some("classipod".into())
        );
        assert_eq!(
            safe_stem("mon-theme2.css", ".css", false),
            Some("mon-theme2".into())
        );
        assert_eq!(
            safe_stem("aurora.css", ".css", false),
            Some("aurora".into())
        );
        assert_eq!(safe_stem("pt-BR.json", ".json", true), Some("pt-BR".into()));
    }

    #[test]
    fn safe_stem_rejette_les_chemins_et_extensions_invalides() {
        assert_eq!(safe_stem("../evil.css", ".css", false), None);
        assert_eq!(safe_stem("a/b.css", ".css", false), None);
        assert_eq!(safe_stem("Classipod.css", ".css", false), None);
        assert_eq!(safe_stem(".css", ".css", false), None);
        assert_eq!(safe_stem("x.txt", ".css", false), None);
    }

    #[test]
    fn valid_custom_id_rejette_reserves_et_builtin() {
        let reserved: Vec<&str> = RESERVED_THEMES.iter().map(|(id, _)| *id).collect();
        let builtin = vec!["aurora".to_string(), "classipod".to_string()];
        // a community pack cannot impersonate an embedded theme (#118)
        assert!(!valid_custom_id("classipod", false, &reserved, &builtin));
        assert!(!valid_custom_id("dark", false, &reserved, &builtin));
        assert!(!valid_custom_id("../x", false, &reserved, &builtin));
        assert!(valid_custom_id("mon-theme", false, &reserved, &builtin));
    }
}
