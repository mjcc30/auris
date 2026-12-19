//! Source management routes (`/api/sources*`): list, add, edit, enable,
//! reorder and remove sources, plus health probes and the playback test.

use axum::Json;
use axum::extract::{Path, State};
use serde::Deserialize;

use auris_core::{AurisError, Source, SourceHealth, SourceKind};

use crate::auth::{mask_opt_secret, mask_secret, normalize_opt_secret, normalize_secret};
use crate::{ApiError, ApiResult, AppState, ToggleBody, offload_io};

pub(crate) async fn get_sources(State(s): State<AppState>) -> Json<Vec<Source>> {
    Json(
        s.sources
            .list()
            .into_iter()
            .map(mask_source_secrets)
            .collect(),
    )
}
pub(crate) async fn post_source(
    State(s): State<AppState>,
    Json(src): Json<Source>,
) -> ApiResult<Json<Source>> {
    let src = normalize_source_secrets_in(src, None);
    s.sources.add(src.clone())?;
    s.persist_sources();
    Ok(Json(mask_source_secrets(src)))
}
pub(crate) async fn delete_source(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<serde_json::Value>> {
    s.sources.remove(&id)?;
    s.health.forget(&id);
    s.persist_sources();
    Ok(Json(serde_json::json!({ "removed": id })))
}

/// `GET /api/sources/health` — latest known health probes (#117).
pub(crate) async fn get_source_health(State(s): State<AppState>) -> Json<Vec<SourceHealth>> {
    Json(s.health.list())
}

/// `POST /api/sources/{id}/probe` — immediate probe of a source (#117):
/// root listing + read of a snippet, result persisted.
pub(crate) async fn probe_source(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<SourceHealth>> {
    let sources = s.sources.clone();
    let handle = tokio::runtime::Handle::current();
    let h = offload_io(move || Ok(handle.block_on(sources.probe(&id)))).await?;
    s.health.record(h.clone());
    Ok(Json(h))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TestPlaybackBody {
    /// Explicit track id (`src://<id>/track/<id>` tail). When absent, the
    /// first audio entry of the source favorites is probed (#538).
    #[serde(default)]
    track_id: Option<String>,
}

/// `POST /api/sources/{id}/test-playback` — resolves one track's signed
/// stream URL server-side to verify the source credentials (#538, Qobuz
/// « Tester la lecture »). The signed URL itself is never returned.
pub(crate) async fn test_playback(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(b): Json<TestPlaybackBody>,
) -> ApiResult<Json<serde_json::Value>> {
    let backend = s
        .sources
        .backend(&id)
        .ok_or_else(|| ApiError(AurisError::SourceNotFound(id.clone())))?;
    let (track_id, track_name) = match b.track_id {
        Some(t) if !t.trim().is_empty() => (t.trim().to_string(), None),
        _ => {
            let sources = s.sources.clone();
            let handle = tokio::runtime::Handle::current();
            let uri = format!("src://{id}/favorites/tracks");
            let entries = offload_io(move || handle.block_on(sources.browse(&uri))).await?;
            let entry = entries.iter().find(|e| e.is_audio).ok_or_else(|| {
                ApiError(AurisError::other(
                    "aucune piste audio dans les favoris pour le test de lecture".to_string(),
                ))
            })?;
            let tid = entry
                .uri
                .rsplit('/')
                .next()
                .filter(|x| !x.is_empty())
                .ok_or_else(|| ApiError(AurisError::other("uri de piste invalide".to_string())))?
                .to_string();
            (tid, Some(entry.name.clone()))
        }
    };
    let (url, format) = backend.test_track(&track_id).await.map_err(ApiError)?;
    if url.trim().is_empty() {
        return Err(ApiError(AurisError::other(
            "la source a renvoyé une URL de lecture vide".to_string(),
        )));
    }
    Ok(Json(serde_json::json!({
        "ok": true,
        "track_id": track_id,
        "track": track_name,
        "format": format,
        "url_ok": true,
    })))
}

#[derive(Deserialize)]
pub(crate) struct MoveBody {
    /// -1 = up, +1 = down in the source order (#117). Legacy; prefer `to`.
    #[serde(default)]
    dir: Option<i32>,
    /// Target index of the source order — drag & drop (#464). Wins over `dir`.
    #[serde(default)]
    to: Option<usize>,
}

/// `POST /api/sources/{id}/move` — reorders sources (try priority, #117).
/// Accepts `to` (absolute index, drag & drop #464) or legacy `dir` (+-1).
pub(crate) async fn move_source(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(b): Json<MoveBody>,
) -> ApiResult<Json<serde_json::Value>> {
    match (b.to, b.dir) {
        (Some(to), _) => s.sources.move_source_to(&id, to)?,
        (None, Some(dir)) => s.sources.move_source(&id, dir)?,
        (None, None) => {
            return Err(ApiError(AurisError::other(
                "corps vide : attendu `to` (index) ou `dir` (+-1)".to_string(),
            )));
        }
    }
    s.persist_sources();
    let order: Vec<String> = s.sources.list().iter().map(|x| x.id.clone()).collect();
    Ok(Json(serde_json::json!({ "id": id, "order": order })))
}
pub(crate) async fn put_source(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(mut src): Json<Source>,
) -> ApiResult<Json<Source>> {
    if src.id != id {
        return Err(
            AurisError::other("l'id du corps doit correspondre a l'URL".to_string()).into(),
        );
    }
    src.id = id.clone();
    let src = normalize_source_secrets_in(src, s.sources.get(&id).as_ref());
    s.sources.update(src.clone())?;
    // the address/params changed: the previous health probe is stale (#314)
    s.health.forget(&id);
    s.persist_sources();
    // re-probe in the background so the badge reflects the new address
    let sources = s.sources.clone();
    let health = s.health.clone();
    tokio::spawn(async move {
        let h = sources.probe(&id).await;
        health.record(h);
    });
    Ok(Json(mask_source_secrets(src)))
}
pub(crate) async fn patch_source(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(b): Json<ToggleBody>,
) -> ApiResult<Json<serde_json::Value>> {
    s.sources.set_enabled(&id, b.enabled)?;
    s.persist_sources();
    Ok(Json(serde_json::json!({ "id": id, "enabled": b.enabled })))
}

/// Masks every secret field of a source exposed over HTTP (#739).
pub(crate) fn mask_source_secrets(mut src: Source) -> Source {
    match &mut src.kind {
        SourceKind::Smb { password, .. } => mask_secret(password),
        SourceKind::Qobuz {
            password,
            app_secret,
            ..
        } => {
            mask_secret(password);
            mask_opt_secret(app_secret);
        }
        SourceKind::Tidal {
            token, session_id, ..
        } => {
            mask_opt_secret(token);
            mask_opt_secret(session_id);
        }
        SourceKind::Spotify { password, .. } => mask_secret(password),
        _ => {}
    }
    src
}

/// Applies the mask/"unchanged" rule of the settings to an edited source
/// (#739). Without a stored source of the same kind, the mask means "empty".
pub(crate) fn normalize_source_secrets_in(mut new: Source, old: Option<&Source>) -> Source {
    let old = old.map(|o| &o.kind);
    match &mut new.kind {
        SourceKind::Smb { password, .. } => {
            let old_pw = match old {
                Some(SourceKind::Smb { password, .. }) => password.as_str(),
                _ => "",
            };
            normalize_secret(password, old_pw);
        }
        SourceKind::Qobuz {
            password,
            app_secret,
            ..
        } => {
            let (old_pw, old_secret) = match old {
                Some(SourceKind::Qobuz {
                    password,
                    app_secret,
                    ..
                }) => (password.as_str(), app_secret.clone()),
                _ => ("", None),
            };
            normalize_secret(password, old_pw);
            normalize_opt_secret(app_secret, &old_secret);
        }
        SourceKind::Tidal {
            token, session_id, ..
        } => {
            let (old_token, old_sid) = match old {
                Some(SourceKind::Tidal {
                    token, session_id, ..
                }) => (token.clone(), session_id.clone()),
                _ => (None, None),
            };
            normalize_opt_secret(token, &old_token);
            normalize_opt_secret(session_id, &old_sid);
        }
        SourceKind::Spotify { password, .. } => {
            let old_pw = match old {
                Some(SourceKind::Spotify { password, .. }) => password.as_str(),
                _ => "",
            };
            normalize_secret(password, old_pw);
        }
        _ => {}
    }
    new
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::TOKEN_MASK;

    fn source(v: serde_json::Value) -> Source {
        serde_json::from_value(v).unwrap()
    }

    fn smb(password: &str) -> Source {
        source(
            serde_json::json!({"id": "nas", "name": "NAS", "enabled": true, "kind": "smb",
            "host": "h", "share": "s", "user": "u", "password": password, "base_path": ""}),
        )
    }

    #[test]
    fn source_secrets_are_masked_739() {
        let out = serde_json::to_value(mask_source_secrets(smb("pw"))).unwrap();
        assert_eq!(out["password"], TOKEN_MASK);
        assert_eq!(out["user"], "u");
        let out = serde_json::to_value(mask_source_secrets(smb(""))).unwrap();
        assert_eq!(out["password"], "", "an empty secret stays empty");

        let q = source(
            serde_json::json!({"id": "q", "name": "Q", "enabled": true, "kind": "qobuz",
            "user": "u", "password": "pw", "quality": "hires", "app_id": "1", "app_secret": "as"}),
        );
        let out = serde_json::to_value(mask_source_secrets(q)).unwrap();
        assert_eq!(
            (&out["password"], &out["app_secret"]),
            (&TOKEN_MASK.into(), &TOKEN_MASK.into())
        );
        assert_eq!(out["app_id"], "1");

        let t = source(
            serde_json::json!({"id": "t", "name": "T", "enabled": true, "kind": "tidal",
            "quality": "hires", "token": "tok", "session_id": "sid"}),
        );
        let out = serde_json::to_value(mask_source_secrets(t)).unwrap();
        assert_eq!(
            (&out["token"], &out["session_id"]),
            (&TOKEN_MASK.into(), &TOKEN_MASK.into())
        );
    }

    #[test]
    fn edited_source_keeps_masked_secrets_739() {
        let old = smb("pw");
        let pw = |s: Source| serde_json::to_value(s).unwrap()["password"].clone();
        assert_eq!(
            pw(normalize_source_secrets_in(smb(TOKEN_MASK), Some(&old))),
            "pw"
        );
        assert_eq!(pw(normalize_source_secrets_in(smb(""), Some(&old))), "");
        assert_eq!(
            pw(normalize_source_secrets_in(smb("new"), Some(&old))),
            "new"
        );
        // no stored source, or another kind: the mask is never stored as a password
        assert_eq!(pw(normalize_source_secrets_in(smb(TOKEN_MASK), None)), "");
        let local = source(
            serde_json::json!({"id": "nas", "name": "NAS", "enabled": true,
            "kind": "local", "path": "/m"}),
        );
        assert_eq!(
            pw(normalize_source_secrets_in(smb(TOKEN_MASK), Some(&local))),
            ""
        );

        let t = |token: &str| {
            source(serde_json::json!({"id": "t", "name": "T", "enabled": true,
            "kind": "tidal", "quality": "hires", "token": token}))
        };
        let tok = |s: Source| serde_json::to_value(s).unwrap()["token"].clone();
        assert_eq!(
            tok(normalize_source_secrets_in(t(TOKEN_MASK), Some(&t("tok")))),
            "tok"
        );
        assert!(tok(normalize_source_secrets_in(t(""), Some(&t("tok")))).is_null());
    }

    #[test]
    fn move_body_to_optionnel_464() {
        // legacy `dir` alone (#117) is still accepted
        let b: MoveBody = serde_urlencoded::from_str("dir=-1").unwrap();
        assert_eq!(b.dir, Some(-1));
        assert!(b.to.is_none());
        // to = index cible du drag & drop (#464), prioritaire sur dir
        let b: MoveBody = serde_urlencoded::from_str("to=2").unwrap();
        assert_eq!(b.to, Some(2));
        assert!(b.dir.is_none());
        let b: MoveBody = serde_urlencoded::from_str("dir=1&to=0").unwrap();
        assert_eq!(b.dir, Some(1));
        assert_eq!(b.to, Some(0));
    }
}
