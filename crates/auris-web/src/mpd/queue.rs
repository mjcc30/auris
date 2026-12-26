//! The play queue: adding, editing and reading it.

use std::ops::Range;

use auris_core::Track;
use auris_player::Reorder;

use super::commands::Ctx;
use super::database;
use super::filter::{self, place};
use super::format::version;
use super::protocol::{CmdResult, Code, ack, bad, number, within};

fn no_song() -> super::protocol::Ack {
    ack(Code::NoExist, "No such song")
}

fn bad_index() -> super::protocol::Ack {
    bad("Bad song index")
}

pub(super) async fn clear(ctx: &mut Ctx<'_>) -> CmdResult {
    ctx.state.engine.clear_queue();
    ctx.state.engine.settled().await;
    Ok(())
}

/// Place of the current song and length of the queue. The state is let go: an
/// edit copies every track of a queue that someone still holds.
fn place_and_len(ctx: &Ctx<'_>) -> (Option<usize>, usize) {
    let st = ctx.state.engine.state();
    (st.queue_index, st.queue.len())
}

/// A place in a queue of `len`: a number, or `+N` after and `-N` before the
/// current song (`current`). At most `len`.
fn position(word: &str, current: Option<usize>, len: usize) -> CmdResult<usize> {
    let relative = |n: &str| {
        let n: usize = number(n)?;
        let current = current.ok_or_else(|| ack(Code::PlayerSync, "No current song"))?;
        CmdResult::Ok((current, n))
    };
    let at = if let Some(n) = word.strip_prefix('+') {
        let (current, n) = relative(n)?;
        current.saturating_add(n).saturating_add(1)
    } else if let Some(n) = word.strip_prefix('-') {
        let (current, n) = relative(n)?;
        current.checked_sub(n).ok_or_else(bad_index)?
    } else {
        number(word)?
    };
    if at > len {
        return Err(bad_index());
    }
    Ok(at)
}

/// Where new songs go in the queue: at the position asked, else at the end.
pub(super) fn place_for(ctx: &Ctx<'_>, word: Option<&String>) -> CmdResult<usize> {
    let Some(word) = word else {
        return Ok(usize::MAX);
    };
    let (current, len) = place_and_len(ctx);
    position(word, current, len)
}

/// What a client names by an address: a web address as it is, a file or a folder
/// of the library, or what a source has without a scan. Whether it is one file.
pub(super) async fn resolve(ctx: &Ctx<'_>, uri: &str) -> CmdResult<(Vec<Track>, bool)> {
    let state = ctx.state;
    if auris_sources::is_http_uri(uri) || uri.starts_with("spotify:") {
        let track = state.library.get_by_uri(uri).unwrap_or_else(|| {
            let source = match uri.starts_with("spotify:") {
                true => "spotify",
                false => "http",
            };
            let mut t = Track::new(uri.to_string(), source.into());
            t.title = crate::play::display_title(uri, &None);
            t.finalize_keys();
            t
        });
        return Ok((vec![track], true));
    }
    let path = place(uri, &ctx.roots);
    // apps add an album as one `add` per file: no walk through the library then
    let file = ctx.roots.uri(&path).unwrap_or_else(|| path.clone());
    if let Some(track) = state.library.get_by_uri(&file) {
        return Ok((vec![track], true));
    }
    let all = state.library.shared_tracks();
    let found = database::under(&all, &ctx.roots, &path);
    if !found.is_empty() {
        return Ok((found.into_iter().cloned().collect(), false));
    }
    let unknown = || ack(Code::NoExist, "No such directory");
    // an address in a streaming source is taken as it is: not every one can
    // look it up
    let source = ctx.roots.source_of(&path);
    let source = source.and_then(|id| state.sources.get(id));
    let trusted = uri.starts_with("src://") && source.is_some_and(|s| !s.kind.is_scannable());
    let uri = match uri.starts_with("src://") {
        true => uri.to_string(),
        false => ctx.roots.uri(&path).ok_or_else(unknown)?,
    };
    if !trusted {
        let (sources, wanted) = (state.sources.clone(), uri.clone());
        let handle = tokio::runtime::Handle::current();
        let stat = tokio::task::spawn_blocking(move || handle.block_on(sources.stat(&wanted)));
        if !matches!(stat.await, Ok(Ok(_))) {
            return Err(unknown());
        }
    }
    let tracks = crate::play::resolve_uri_tracks(state, &uri, &None)
        .await
        .map_err(|e| ack(Code::System, e.to_string()))?;
    let one = tracks.len() == 1 && tracks[0].uri == uri;
    Ok((tracks, one))
}

/// `add URI [POS]`, and `addid` for one song, which answers its number.
pub(super) async fn add(ctx: &mut Ctx<'_>, args: &[String], with_id: bool) -> CmdResult {
    let (tracks, one) = resolve(ctx, &args[0]).await?;
    if with_id && !one {
        return Err(no_song());
    }
    let at = place_for(ctx, args.get(1))?;
    let first = ctx.state.engine.enqueue_at(at, tracks);
    if let (true, Some(id)) = (with_id, first) {
        ctx.out.pair("Id", id);
    }
    Ok(())
}

async fn remove(ctx: &Ctx<'_>, range: Range<usize>) {
    ctx.state.engine.remove_queue_items(range);
    ctx.state.engine.settled().await;
}

pub(super) async fn delete(ctx: &mut Ctx<'_>, args: &[String]) -> CmdResult {
    let len = ctx.state.engine.state().queue.len();
    let range = within(&args[0], len)?;
    remove(ctx, range).await;
    Ok(())
}

/// Place of the entry whose number is `word`.
pub(super) fn position_of(ctx: &Ctx<'_>, word: &str) -> CmdResult<usize> {
    let id: u32 = number(word)?;
    let queue = ctx.state.engine.state().queue;
    queue.position_of(id).ok_or_else(no_song)
}

pub(super) async fn delete_id(ctx: &mut Ctx<'_>, args: &[String]) -> CmdResult {
    let at = position_of(ctx, &args[0])?;
    remove(ctx, at..at + 1).await;
    Ok(())
}

async fn reorder(ctx: &Ctx<'_>, how: Reorder) {
    ctx.state.engine.reorder_queue(how);
    ctx.state.engine.settled().await;
}

/// Moves the entries of `range` so that the first one comes at `to`.
async fn move_range(ctx: &Ctx<'_>, range: Range<usize>, to: &str) -> CmdResult {
    let (current, len) = place_and_len(ctx);
    let left = len.checked_sub(range.len()).ok_or_else(bad_index)?;
    // `+N` and `-N` count from the current song, which must stay where it is
    let current = current
        .filter(|i| !range.contains(i))
        .map(|i| match i >= range.end {
            true => i - range.len(),
            false => i,
        });
    let to = position(to, current, left)?;
    reorder(ctx, Reorder::Move { range, to }).await;
    Ok(())
}

pub(super) async fn move_entries(ctx: &mut Ctx<'_>, args: &[String]) -> CmdResult {
    let len = ctx.state.engine.state().queue.len();
    let range = within(&args[0], len)?;
    move_range(ctx, range, &args[1]).await
}

pub(super) async fn move_id(ctx: &mut Ctx<'_>, args: &[String]) -> CmdResult {
    let at = position_of(ctx, &args[0])?;
    move_range(ctx, at..at + 1, &args[1]).await
}

pub(super) async fn swap(ctx: &mut Ctx<'_>, a: usize, b: usize) -> CmdResult {
    if a.max(b) >= ctx.state.engine.state().queue.len() {
        return Err(bad_index());
    }
    reorder(ctx, Reorder::Swap(a, b)).await;
    Ok(())
}

pub(super) async fn shuffle(ctx: &mut Ctx<'_>, args: &[String]) -> CmdResult {
    let len = ctx.state.engine.state().queue.len();
    let range = match args.first() {
        Some(word) => within(word, len)?,
        None => 0..len,
    };
    reorder(ctx, Reorder::Shuffle(range)).await;
    Ok(())
}

/// The entries of `range`, with their tags.
fn entries(ctx: &mut Ctx<'_>, range: Range<usize>) {
    let queue = ctx.state.engine.state().queue;
    let numbered = queue.iter().zip(queue.ids()).enumerate();
    for (pos, (t, &id)) in numbered.take(range.end).skip(range.start) {
        ctx.out.entry(t, pos, id, &ctx.roots, ctx.tags);
    }
}

pub(super) fn playlist_info(ctx: &mut Ctx<'_>, args: &[String]) -> CmdResult {
    let len = ctx.state.engine.state().queue.len();
    let range = match args.first() {
        Some(word) => within(word, len)?,
        None => 0..len,
    };
    entries(ctx, range);
    Ok(())
}

pub(super) fn playlist_id(ctx: &mut Ctx<'_>, args: &[String]) -> CmdResult {
    let range = match args.first() {
        Some(word) => {
            let at = position_of(ctx, word)?;
            at..at + 1
        }
        None => 0..usize::MAX,
    };
    entries(ctx, range);
    Ok(())
}

pub(super) fn current_song(ctx: &mut Ctx<'_>) {
    let st = ctx.state.engine.state();
    let Some(pos) = st.queue_index else {
        return;
    };
    // the player knows more than the queue: the tags the decoder read
    let track = st.current.as_ref().or(st.queue.get(pos));
    if let (Some(t), Some(&id)) = (track, st.queue.ids().get(pos)) {
        ctx.out.entry(t, pos, id, &ctx.roots, ctx.tags);
    }
}

/// `plchanges VERSION [START:END]`: the whole queue when it has another version.
/// `positions`: only the place and number of each entry (`plchangesposid`).
pub(super) fn changes(ctx: &mut Ctx<'_>, args: &[String], positions: bool) -> CmdResult {
    let known: u32 = number(&args[0])?;
    let queue = ctx.state.engine.state().queue;
    if known == version(queue.rev()) {
        return Ok(());
    }
    let range = match args.get(1) {
        Some(word) => super::protocol::range(word)?,
        None => 0..usize::MAX,
    };
    if !positions {
        entries(ctx, range);
        return Ok(());
    }
    let ids = queue.ids().iter().enumerate();
    for (pos, id) in ids.take(range.end).skip(range.start) {
        ctx.out.pair("cpos", pos);
        ctx.out.pair("Id", id);
    }
    Ok(())
}

/// `playlistfind` (exact) and `playlistsearch` (without case).
pub(super) fn find(ctx: &mut Ctx<'_>, args: &[String], folded: bool) -> CmdResult {
    let query = filter::parse(args, &ctx.roots, folded)?;
    let queue = ctx.state.engine.state().queue;
    let found = queue
        .iter()
        .zip(queue.ids())
        .enumerate()
        .filter(|(_, (t, _))| query.filter.matches(t, &ctx.roots));
    for (pos, (t, &id)) in database::windowed(found, &query) {
        ctx.out.entry(t, pos, id, &ctx.roots, ctx.tags);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_is_a_number_or_counts_from_the_current_song_1096() {
        assert_eq!(position("2", None, 3), Ok(2));
        assert_eq!(position("3", None, 3), Ok(3));
        assert!(position("4", None, 3).is_err());
        assert_eq!(position("+0", Some(1), 3), Ok(2));
        assert_eq!(position("-0", Some(1), 3), Ok(1));
        assert!(position("-2", Some(1), 3).is_err());
        assert!(position("+0", None, 3).is_err());
        assert!(position(&format!("+{}", usize::MAX), Some(1), 3).is_err());
    }
}
