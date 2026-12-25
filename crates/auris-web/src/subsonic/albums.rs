//! `getAlbumList`/`getAlbumList2`: album list sorting and paging.

use std::collections::HashMap;

use axum::response::Response;
use serde_json::{Value, json};

use super::{
    handlers::Call,
    reply::ok,
    serialize::Entities,
    util::{get_usize, param},
};
use crate::AppState;

pub(super) fn answer(call: &Call) -> Option<Response> {
    Some(match call.method {
        "getAlbumList" => album_list(call.state, call.params, "albumList"),
        "getAlbumList2" => album_list(call.state, call.params, "albumList2"),
        _ => return None,
    })
}

/// Sorts albums according to the `type` of getAlbumList/getAlbumList2.
fn sort_albums(
    mut albums: Vec<auris_core::Album>,
    r#type: &str,
    genre: Option<&str>,
    lib: &auris_library::Library,
) -> Vec<auris_core::Album> {
    match r#type {
        "alphabeticalByArtist" => albums.sort_by(|a, b| {
            a.artist
                .to_lowercase()
                .cmp(&b.artist.to_lowercase())
                .then(a.title.to_lowercase().cmp(&b.title.to_lowercase()))
        }),
        "byGenre" => {
            if let Some(g) = genre {
                let g = g.to_lowercase();
                albums.retain(|a| {
                    lib.album(&a.id)
                        .map(|(_, ts)| {
                            ts.iter().any(|t| {
                                t.genre.as_deref().map(|x| x.to_lowercase()) == Some(g.clone())
                            })
                        })
                        .unwrap_or(false)
                });
            }
            albums.sort_by_key(|a| a.title.to_lowercase());
        }
        "recent" | "byYear" => {
            albums.sort_by(|a, b| b.year.cmp(&a.year).then(a.title.cmp(&b.title)))
        }
        "random" => {
            // simple deterministic draw by id to stay reproducible
            albums.sort_by(|a, b| {
                let ha =
                    a.id.bytes()
                        .fold(0u64, |acc, b| acc.wrapping_mul(31).wrapping_add(b as u64));
                let hb =
                    b.id.bytes()
                        .fold(0u64, |acc, b| acc.wrapping_mul(31).wrapping_add(b as u64));
                ha.cmp(&hb)
            });
        }
        _ => albums.sort_by_key(|a| a.title.to_lowercase()), // alphabeticalByName + default
    }
    albums
}

/// `getAlbumList` (`key` = `albumList`) and `getAlbumList2` (`albumList2`):
/// same data.
fn album_list(s: &AppState, params: &HashMap<String, String>, key: &str) -> Response {
    let albums = match param(params, "type").unwrap_or("alphabeticalByName") {
        // favorites (#103): starred albums via star/getStarred2
        "starred" => s.library.favorite_albums(),
        "frequent" => Vec::new(),
        r#type => sort_albums(
            s.library.albums(),
            r#type,
            param(params, "genre"),
            &s.library,
        )
        .into_iter()
        .skip(get_usize(params, "offset", 0))
        .take(get_usize(params, "size", 500))
        .collect(),
    };
    let entities = Entities::load(&s.library);
    let albums: Vec<Value> = albums.iter().map(|a| entities.album(a, None)).collect();
    ok(json!({ key: { "album": albums } }))
}
