//! `getAlbumList`/`getAlbumList2`: album list sorting and paging.

use std::collections::HashMap;

use axum::response::Response;
use serde_json::{Value, json};

use super::{
    reply::ok,
    serialize::album_json,
    stars::Stars,
    util::{get_usize, param},
};
use crate::AppState;

/// Sorts albums according to the `type` of getAlbumList/getAlbumList2.
pub(super) fn sort_albums(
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

pub(super) fn album_list(s: &AppState, params: &HashMap<String, String>) -> Response {
    let r#type = param(params, "type").unwrap_or("alphabeticalByName");
    let stars = Stars::load(&s.library);
    if r#type == "starred" {
        // favorites (#103): starred albums via star/getStarred2
        let albums: Vec<Value> = s
            .library
            .favorite_albums()
            .iter()
            .map(|a| album_json(a, None, &stars))
            .collect();
        return ok(json!({ "albumList2": { "album": albums } }));
    }
    if r#type == "frequent" {
        return ok(json!({ "albumList2": { "album": [] } }));
    }
    let offset = get_usize(params, "offset", 0);
    let size = get_usize(params, "size", 500);
    let genre = param(params, "genre");
    let mut albums = s.library.albums();
    albums = sort_albums(albums, r#type, genre, &s.library);
    let albums: Vec<Value> = albums
        .into_iter()
        .skip(offset)
        .take(size)
        .map(|a| album_json(&a, None, &stars))
        .collect();
    ok(json!({ "albumList2": { "album": albums } }))
}
