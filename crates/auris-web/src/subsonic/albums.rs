//! `getAlbumList`/`getAlbumList2`: the parameters of `Library::album_list`.

use std::collections::HashMap;

use auris_core::AlbumList;
use auris_library::Library;
use serde_json::{Value, json};

use super::{
    handlers::Call,
    reply::{Reply, missing, ok},
    serialize::{AlbumShape, Entities},
    util::{get_offset, get_usize, param, year},
};

pub(super) fn answer(call: &Call) -> Option<Reply> {
    let (lib, params) = (&call.state.library, call.params);
    Some(match call.method {
        "getAlbumList" => album_list(lib, params, "albumList", Entities::album_folder),
        "getAlbumList2" => album_list(lib, params, "albumList2", Entities::album_entry),
        _ => return None,
    })
}

fn album_list<'a>(
    lib: &'a Library,
    params: &HashMap<String, String>,
    key: &str,
    shape: AlbumShape<'a>,
) -> Reply {
    let list = match param(params, "type").unwrap_or_default() {
        "alphabeticalByArtist" => AlbumList::ByArtist,
        "newest" => AlbumList::Newest,
        "recent" => AlbumList::Recent,
        "frequent" => AlbumList::Frequent,
        "random" => AlbumList::Random,
        "starred" => AlbumList::Starred,
        "byYear" => match (year(params, "fromYear"), year(params, "toYear")) {
            (Some(from), Some(to)) => AlbumList::ByYear(from, to),
            (None, _) => return missing("fromYear"),
            (_, None) => return missing("toYear"),
        },
        "byGenre" => match param(params, "genre") {
            Some(genre) => AlbumList::ByGenre(genre),
            None => return missing("genre"),
        },
        _ => AlbumList::ByName, // alphabeticalByName + default
    };
    let (offset, size) = (get_offset(params, "offset"), get_usize(params, "size", 500));
    let entities = Entities::load(lib);
    let albums = lib.album_list(list, offset, size);
    let albums: Vec<Value> = albums.iter().map(|a| shape(&entities, a)).collect();
    ok(json!({ key: { "album": albums } }))
}
