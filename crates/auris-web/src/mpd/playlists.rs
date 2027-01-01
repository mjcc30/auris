//! The stored playlists: the ones of the web page and of Subsonic.

use std::collections::HashSet;

use auris_core::{AurisError, Playlist, Track, fold, totals};
use auris_library::Songs;

use super::commands::Ctx;
use super::protocol::{Ack, CmdResult, Code, ack, bad, number, range, within};
use super::{database, filter, queue};

impl From<AurisError> for Ack {
    fn from(e: AurisError) -> Self {
        ack(Code::System, e.to_string())
    }
}

fn unknown() -> Ack {
    ack(Code::NoExist, "No such playlist")
}

fn taken() -> Ack {
    ack(Code::Exist, "Playlist already exists")
}

/// The playlists by name, with the name the apps see. MPD only knows them by
/// name and Auris can have several of one name: a number tells them apart, the
/// oldest has none. MPD has no `/` in a name: M.A.L.P. takes it for a folder and
/// then shows no playlist at all, so they see U+2215, which looks the same.
fn named(playlists: Vec<Playlist>) -> Vec<(String, Playlist)> {
    let mut used = HashSet::new();
    let mut all: Vec<(String, Playlist)> = Vec::new();
    // the newest comes first
    for p in playlists.into_iter().rev() {
        let name = p.name.replace(['\n', '\r'], " ").replace('/', "\u{2215}");
        let mut shown = name.clone();
        let mut n = 1;
        while !used.insert(shown.clone()) {
            n += 1;
            shown = format!("{name} ({n})");
        }
        all.push((shown, p));
    }
    all.sort_by_cached_key(|(name, _)| (fold(name), name.clone()));
    all
}

fn find(ctx: &Ctx<'_>, name: &str) -> Option<Playlist> {
    find_in(ctx.state.library.playlists(), name)
}

fn find_in(playlists: Vec<Playlist>, name: &str) -> Option<Playlist> {
    // Auris stores names without the spaces around them
    let name = name.trim();
    // no shown name has a `/`: with one, it is the name in the web page
    let real = name.contains('/');
    let mut all = named(playlists).into_iter();
    all.find(|(shown, p)| if real { &p.name } else { shown } == name)
        .map(|(_, p)| p)
}

/// A name that MPD accepts for a new playlist.
fn new_name(name: &str) -> CmdResult<&str> {
    match name.trim() {
        name if name.is_empty() || name.contains(['/', '\n', '\r']) => {
            Err(bad("Bad playlist name"))
        }
        name => Ok(name),
    }
}

/// The playlist a command changes. A name made in the web page may have a `/`.
fn existing(ctx: &Ctx<'_>, name: &str) -> CmdResult<Playlist> {
    match find(ctx, name) {
        Some(p) => Ok(p),
        None => Err(new_name(name).err().unwrap_or_else(unknown)),
    }
}

fn has_own_songs(p: &Playlist) -> CmdResult {
    match p.rules {
        None => Ok(()),
        Some(_) => {
            let message = "The songs of a smart playlist come from its rules";
            Err(ack(Code::Permission, message))
        }
    }
}

/// Whether songs can be added under this name, said before the songs that are
/// not in the library enter it.
fn takes_songs(ctx: &Ctx<'_>, name: &str) -> CmdResult {
    match find(ctx, name) {
        Some(p) => has_own_songs(&p),
        None => new_name(name).map(|_| ()),
    }
}

/// Changes the songs of a playlist, from what they are at that moment.
fn edit(
    ctx: &Ctx<'_>,
    name: &str,
    change: impl FnOnce(&mut Playlist, &Songs) -> CmdResult,
) -> CmdResult {
    let id = existing(ctx, name)?.id;
    let edited = ctx.state.library.edit_playlist(&id, None, |p, songs| {
        has_own_songs(p)?;
        change(p, songs)
    });
    edited?.map(|_| ()).ok_or_else(unknown)
}

/// The ids of these songs in the library. A playlist holds nothing else, so a
/// song that is not there yet enters it, as from the web page.
fn recorded<'a>(
    ctx: &Ctx<'_>,
    songs: impl IntoIterator<Item = &'a Track>,
) -> CmdResult<Vec<String>> {
    let library = &ctx.state.library;
    let mut songs: Vec<Track> = songs.into_iter().cloned().collect();
    let mut new = Vec::new();
    for t in &mut songs {
        if library.track(&t.id).is_some() {
            continue;
        }
        match library.get_by_uri(&t.uri) {
            Some(known) => t.id = known.id,
            None => new.push(t),
        }
    }
    library.upsert_tracks(new)?;
    Ok(songs.into_iter().map(|t| t.id).collect())
}

/// Adds to a playlist at a place, else at its end, and creates it if needed.
fn insert(ctx: &Ctx<'_>, name: &str, ids: Vec<String>, at: Option<usize>) -> CmdResult {
    let library = &ctx.state.library;
    if find(ctx, name).is_none() {
        let name = new_name(name)?;
        if at.is_some_and(|at| at > 0) {
            return Err(bad("Bad position"));
        }
        // `None`: another client was faster, its playlist gets the songs
        if library.create_playlist_if_new(name, ids.clone())?.is_some() {
            return Ok(());
        }
    }
    edit(ctx, name, |p, songs| {
        match at {
            None => p.track_ids.extend(ids),
            Some(at) if at > songs.count(p)? => return Err(bad("Bad position")),
            Some(at) => songs.insert(p, at, ids)?,
        }
        Ok(())
    })
}

/// `listplaylists`, also at the end of the top folder.
pub(super) fn list(ctx: &mut Ctx<'_>) {
    for (name, p) in named(ctx.state.library.playlists()) {
        ctx.out.pair("playlist", name);
        let changed = p.changed_at.unwrap_or(p.created_at);
        ctx.out.date("Last-Modified", changed);
    }
}

/// The songs of the playlist named `args[0]`, cut to the range `args[1]`.
fn songs(ctx: &Ctx<'_>, args: &[String]) -> CmdResult<Vec<Track>> {
    let window = match args.get(1) {
        Some(word) => range(word)?,
        None => 0..usize::MAX,
    };
    let id = find(ctx, &args[0]).ok_or_else(unknown)?.id;
    // the rules of a smart playlist are read here
    let (_, tracks) = ctx.state.library.playlist(&id).ok_or_else(unknown)?;
    Ok(tracks
        .into_iter()
        .take(window.end)
        .skip(window.start)
        .collect())
}

pub(super) fn list_songs(ctx: &mut Ctx<'_>, args: &[String], tags: bool) -> CmdResult {
    for t in songs(ctx, args)? {
        match tags {
            true => ctx.out.song(&t, &ctx.roots, ctx.tags),
            false => ctx.out.text("file", &ctx.roots.path(&t.uri)),
        }
    }
    Ok(())
}

pub(super) fn length(ctx: &mut Ctx<'_>, args: &[String]) -> CmdResult {
    let sum = totals(&songs(ctx, args)?);
    ctx.out.pair("songs", sum.songs);
    ctx.out.pair("playtime", sum.seconds.round() as u64);
    Ok(())
}

/// `load NAME [START:END] [POS]`: after the queue, or at a place in it.
pub(super) fn load(ctx: &mut Ctx<'_>, args: &[String]) -> CmdResult {
    let tracks = songs(ctx, args)?;
    let at = queue::place_for(ctx, args.get(2))?;
    ctx.state.engine.enqueue_at(at, tracks);
    Ok(())
}

/// `save NAME [create | append | replace]`: the queue as a playlist.
pub(super) fn save(ctx: &mut Ctx<'_>, args: &[String]) -> CmdResult {
    let name = &args[0];
    let mode = args.get(1).map_or("create", String::as_str);
    let queue = ctx.state.engine.state().queue;
    match mode {
        "create" => {
            if find(ctx, name).is_some() {
                return Err(taken());
            }
            let name = new_name(name)?;
            let ids = recorded(ctx, queue.iter())?;
            let made = ctx.state.library.create_playlist_if_new(name, ids)?;
            made.map(|_| ()).ok_or_else(taken)
        }
        "append" | "replace" => {
            has_own_songs(&existing(ctx, name)?)?;
            let ids = recorded(ctx, queue.iter())?;
            edit(ctx, name, |p, _| {
                if mode == "replace" {
                    p.track_ids.clear();
                }
                p.track_ids.extend(ids);
                Ok(())
            })
        }
        _ => Err(bad(
            "Unrecognized save mode, expected one of 'create', 'append', 'replace'",
        )),
    }
}

pub(super) fn remove(ctx: &mut Ctx<'_>, args: &[String]) -> CmdResult {
    let id = existing(ctx, &args[0])?.id;
    match ctx.state.library.delete_playlist(&id)? {
        true => Ok(()),
        false => Err(unknown()),
    }
}

pub(super) fn rename(ctx: &mut Ctx<'_>, args: &[String]) -> CmdResult {
    let name = new_name(&args[1])?;
    if find(ctx, name).is_some() {
        return Err(taken());
    }
    let id = existing(ctx, &args[0])?.id;
    let renamed = ctx.state.library.edit_playlist(&id, None, |p, songs| {
        // once more: nothing else is written from here on
        if find_in(songs.playlists()?, name).is_some() {
            return Err(taken());
        }
        p.name = name.to_string();
        Ok(())
    });
    renamed?.map(|_| ()).ok_or_else(unknown)
}

/// `playlistadd NAME URI [POS]`: a song, or all those of a folder.
pub(super) async fn add(ctx: &mut Ctx<'_>, args: &[String]) -> CmdResult {
    let at = args.get(2).map(|word| number(word)).transpose()?;
    takes_songs(ctx, &args[0])?;
    let (tracks, _) = queue::resolve(ctx, &args[1]).await?;
    let ids = recorded(ctx, &tracks)?;
    insert(ctx, &args[0], ids, at)
}

/// `searchaddpl NAME FILTER [sort TYPE] [window START:END] [position POS]`
pub(super) fn search_add(ctx: &mut Ctx<'_>, args: &[String]) -> CmdResult {
    let (name, query) = (&args[0], &args[1..]);
    let (query, at) = match query {
        [query @ .., word, at] if word.eq_ignore_ascii_case("position") => {
            (query, Some(number(at)?))
        }
        query => (query, None),
    };
    let query = filter::parse(query, &ctx.roots, true)?;
    takes_songs(ctx, name)?;
    let all = ctx.state.library.shared_tracks();
    let found = database::select(&all, &ctx.roots, &query);
    // as MPD: nothing found creates nothing
    if found.is_empty() {
        return Ok(());
    }
    let ids = found.into_iter().map(|t| t.id.clone()).collect();
    insert(ctx, name, ids, at)
}

/// `playlistdelete NAME POS`, or a range.
pub(super) fn delete(ctx: &mut Ctx<'_>, args: &[String]) -> CmdResult {
    edit(ctx, &args[0], |p, songs| {
        let range = within(&args[1], songs.count(p)?)?;
        songs.take(p, range)?;
        Ok(())
    })
}

/// `playlistmove NAME FROM TO`; `FROM` can be a range, `TO` is where its first
/// song comes.
pub(super) fn move_songs(ctx: &mut Ctx<'_>, args: &[String]) -> CmdResult {
    let (range, to) = (range(&args[1])?, number::<usize>(&args[2])?);
    if range.end == usize::MAX {
        return Err(bad("Open-ended range not supported"));
    }
    edit(ctx, &args[0], |p, songs| {
        let len = songs.count(p)?;
        if range.end > len || to > len - range.len() {
            return Err(bad("Bad range"));
        }
        let moved = songs.take(p, range)?;
        songs.insert(p, to, moved)?;
        Ok(())
    })
}

pub(super) fn clear(ctx: &mut Ctx<'_>, args: &[String]) -> CmdResult {
    edit(ctx, &args[0], |p, _| {
        p.track_ids.clear();
        Ok(())
    })
}
