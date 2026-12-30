//! Routes of the UI packs and of the theme catalog.

use axum::{
    Router,
    routing::{get, post},
};

use super::{
    delete_locale, delete_theme, get_locale_json, get_packs, get_theme_asset, get_theme_catalog,
    get_theme_css, post_install_theme_from_catalog, post_locale, post_theme,
};
use crate::AppState;

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/api/packs", get(get_packs))
        .route(
            "/api/packs/theme/{file}",
            get(get_theme_css).post(post_theme).delete(delete_theme),
        )
        .route(
            "/api/packs/locale/{file}",
            get(get_locale_json).post(post_locale).delete(delete_locale),
        )
        .route("/api/packs/theme-asset/{file}", get(get_theme_asset))
        // community theme catalog (#155)
        .route("/api/themes/catalog", get(get_theme_catalog))
        .route(
            "/api/themes/{id}/install-from-catalog",
            post(post_install_theme_from_catalog),
        )
}
