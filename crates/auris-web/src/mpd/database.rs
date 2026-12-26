//! What the library holds: searches, lists, counts, folders and scans.

use auris_core::{
    Node, Roots, Tag, Track, distinct_values, is_under, sort_tracks, totals, totals_by, tree_key,
    walk,
};

use super::commands::Ctx;
use super::filter::{self, Query, place};
use super::format::{NamedTag, Reply, tag_by_name};
use super::protocol::{CmdResult, Code, ack, bad};

/// The tracks in `folder`, in the order of the tree.
pub(super) fn under<'a>(tracks: &'a [Track], roots: &Roots, folder: &str) -> Vec<&'a Track> {
    let mut found: Vec<(String, &Track)> = tracks
        .iter()
        .filter_map(|t| {
            let path = roots.path(&t.uri);
            is_under(&path, folder).then(|| (tree_key(&path), t))
        })
        .collect();
    found.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    found.into_iter().map(|(_, t)| t).collect()
}

/// What `window` keeps of the matches.
pub(super) fn windowed<T>(
    found: impl Iterator<Item = T>,
    query: &Query,
) -> impl Iterator<Item = T> {
    let window = query.window.clone().unwrap_or(0..usize::MAX);
    found.take(window.end).skip(window.start)
}

/// The matches of a query, sorted as asked (else as the tree) and cut.
pub(super) fn select<'a>(tracks: &'a [Track], roots: &Roots, query: &Query) -> Vec<&'a Track> {
    let matches = tracks.iter().filter(|t| query.filter.matches(t, roots));
    let mut found: Vec<&Track> = matches.collect();
    found.sort_by_cached_key(|t| tree_key(&roots.path(&t.uri)));
    if let Some((order, descending)) = query.sort {
        sort_tracks(&mut found, order, descending);
    }
    windowed(found.into_iter(), query).collect()
}

/// `find` and `search`.
pub(super) fn find(ctx: &mut Ctx<'_>, args: &[String], folded: bool) -> CmdResult {
    let query = filter::parse(args, &ctx.roots, folded)?;
    let all = ctx.state.library.shared_tracks();
    for t in select(&all, &ctx.roots, &query) {
        ctx.out.song(t, &ctx.roots, ctx.tags);
    }
    Ok(())
}

/// `findadd` and `searchadd`.
pub(super) fn find_add(ctx: &mut Ctx<'_>, args: &[String], folded: bool) -> CmdResult {
    let query = filter::parse(args, &ctx.roots, folded)?;
    let all = ctx.state.library.shared_tracks();
    let found = select(&all, &ctx.roots, &query);
    let found = found.into_iter().cloned().collect();
    ctx.state.engine.enqueue_all(found);
    Ok(())
}

/// `count` and `searchcount`.
pub(super) fn count(ctx: &mut Ctx<'_>, args: &[String], folded: bool) -> CmdResult {
    let query = filter::parse(args, &ctx.roots, folded)?;
    let all = ctx.state.library.shared_tracks();
    let found = all.iter().filter(|t| query.filter.matches(t, &ctx.roots));
    let add = |out: &mut Reply, sum: auris_core::Totals| {
        out.pair("songs", sum.songs);
        out.pair("playtime", sum.seconds.round() as u64);
    };
    match query.group.first() {
        Some(&group) => {
            for (value, sum) in totals_by(found, group.tag) {
                ctx.out.text(group.name, &value);
                add(ctx.out, sum);
            }
        }
        None => add(ctx.out, totals(found)),
    }
    Ok(())
}

/// `list TYPE [FILTER] [group TYPE]…`
pub(super) fn list(ctx: &mut Ctx<'_>, args: &[String]) -> CmdResult {
    let tag = tag_by_name(&args[0]).ok_or_else(|| bad(format!("Unknown tag type: {}", args[0])))?;
    let rest = &args[1..];
    // the old form `list album ARTIST`
    let query = match rest {
        [artist] if tag.tag == Some(Tag::Album) && !artist.starts_with('(') => {
            filter::parse(&["artist".into(), artist.clone()], &ctx.roots, false)?
        }
        rest => filter::parse(rest, &ctx.roots, false)?,
    };
    // as MPD: the last group asked is the outermost
    let columns: Vec<NamedTag> = query.group.iter().rev().copied().chain([tag]).collect();
    // each repeat would multiply the rows of a track with several genres
    if (1..columns.len()).any(|i| columns[..i].contains(&columns[i])) {
        return Err(bad("Conflicting group"));
    }
    let all = ctx.state.library.shared_tracks();
    let found = all.iter().filter(|t| query.filter.matches(t, &ctx.roots));
    let tags: Vec<Option<Tag>> = columns.iter().map(|c| c.tag).collect();
    let mut last: Vec<String> = Vec::new();
    for row in distinct_values(found, &tags) {
        // a value of a group is said again only when it changes
        let same = row.iter().zip(&last).take_while(|(a, b)| a == b).count();
        for (column, value) in columns.iter().zip(&row).skip(same) {
            ctx.out.text(column.name, value);
        }
        last = row;
    }
    Ok(())
}

/// How a folder is listed.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Listing {
    /// `lsinfo`: its content, songs with their tags.
    Info,
    /// `listall`: names, at any depth.
    All,
    /// `listallinfo`
    AllInfo,
    /// `listfiles`: its content, by the last part of each name.
    Files,
}

pub(super) fn folder(ctx: &mut Ctx<'_>, args: &[String], listing: Listing) -> CmdResult {
    let path = args.first().map_or(String::new(), |p| place(p, &ctx.roots));
    let all = ctx.state.library.shared_tracks();
    let found = under(&all, &ctx.roots, &path);
    let paths: Vec<_> = found.iter().map(|t| ctx.roots.path(&t.uri)).collect();
    let recursive = matches!(listing, Listing::All | Listing::AllInfo);
    let nodes = match walk(&paths, &path, recursive) {
        Some(nodes) => nodes,
        // a source without any track yet
        None if !path.contains('/') && ctx.roots.uri(&path).is_some() => Vec::new(),
        None => return Err(ack(Code::NoExist, "No such directory")),
    };
    let is_folder = !paths.iter().any(|p| p == path.as_str());
    if recursive && !path.is_empty() && is_folder {
        ctx.out.text("directory", &path);
    }
    let name = |p: &str| match listing {
        Listing::Files => p.rsplit('/').next().unwrap_or(p).to_string(),
        _ => p.to_string(),
    };
    for node in nodes {
        match node {
            Node::Folder(dir) => ctx.out.text("directory", &name(dir)),
            Node::File(i) => match listing {
                Listing::All => ctx.out.text("file", &paths[i]),
                Listing::Info | Listing::AllInfo => {
                    ctx.out.song(found[i], &ctx.roots, ctx.tags);
                }
                Listing::Files => {
                    ctx.out.text("file", &name(&paths[i]));
                    if let Some(size) = found[i].size_bytes {
                        ctx.out.pair("size", size);
                    }
                    if let Some(at) = found[i].modified_at {
                        ctx.out.date("Last-Modified", at);
                    }
                }
            },
        }
    }
    if listing == Listing::Info && path.is_empty() {
        super::playlists::list(ctx);
    }
    Ok(())
}

/// `update` and `rescan`: the scan of Auris, of one source or of all.
pub(super) fn update(ctx: &mut Ctx<'_>, args: &[String]) -> CmdResult {
    let library = &ctx.state.library;
    let path = args.first().map_or(String::new(), |p| place(p, &ctx.roots));
    let source = match path.as_str() {
        "" => None,
        path => {
            let source = ctx.roots.source_of(path);
            let source = source.and_then(|id| ctx.state.sources.get(id));
            Some(source.ok_or_else(|| ack(Code::NoExist, "No such directory"))?)
        }
    };
    // the library refuses it too, but in the language of the web page
    if source.as_ref().is_some_and(|s| !s.kind.is_scannable()) {
        return Err(ack(Code::NoExist, "Nothing to scan"));
    }
    // a scan that already runs is the answer
    if !library.scan_status().running {
        let started = match source {
            Some(source) => library.scan_source(&source.id),
            None => library.scan_all(),
        };
        if let Err(e) = started
            && !library.scan_status().running
        {
            return Err(ack(Code::System, e.to_string()));
        }
    }
    let scans = library.changes().borrow().scans;
    ctx.out.pair("updating_db", scans.div_ceil(2).max(1));
    Ok(())
}
