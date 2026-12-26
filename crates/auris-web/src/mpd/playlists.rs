//! The stored playlists, read and loaded. Editing them is not served yet.

use auris_core::{Playlist, Track, fold};

use super::commands::Ctx;
use super::protocol::{CmdResult, Code, ack, number, range};

/// The playlists by name.
fn sorted(ctx: &Ctx<'_>) -> Vec<Playlist> {
    let mut all = ctx.state.library.playlists();
    all.sort_by_cached_key(|p| (fold(&p.name), p.name.clone()));
    all
}

/// `listplaylists`, also at the end of the top folder.
pub(super) fn list(ctx: &mut Ctx<'_>) {
    for p in sorted(ctx) {
        ctx.out.text("playlist", &p.name);
        let changed = p.changed_at.unwrap_or(p.created_at);
        ctx.out.date("Last-Modified", changed);
    }
}

/// The songs of the playlist named `args[0]`, cut to the range `args[1]`.
fn songs(ctx: &Ctx<'_>, args: &[String]) -> CmdResult<Vec<Track>> {
    let unknown = || ack(Code::NoExist, "No such playlist");
    let window = match args.get(1) {
        Some(word) => range(word)?,
        None => 0..usize::MAX,
    };
    let named = sorted(ctx).into_iter().find(|p| p.name == args[0]);
    let id = named.ok_or_else(unknown)?.id;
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

/// `load NAME [START:END] [POS]`: after the queue, or at a place in it.
pub(super) fn load(ctx: &mut Ctx<'_>, args: &[String]) -> CmdResult {
    let tracks = songs(ctx, args)?;
    let eng = &ctx.state.engine;
    let at = match args.get(2) {
        Some(word) => number(word)?,
        None => usize::MAX,
    };
    eng.enqueue_at(at, tracks);
    Ok(())
}
