//! The commands: which exist, their arguments, and the small answers.

use auris_core::{AUDIO_EXTENSIONS, Roots, Tag};

use super::database::{self, Listing};
use super::format::{Reply, TagMask, status, tag_by_name, tag_name};
use super::protocol::{CmdResult, Code, ack, bad, number};
use super::{covers, playback, playlists, queue};
use crate::AppState;

/// Any number of arguments.
const MANY: usize = usize::MAX;

/// Every command Auris answers, with the least and most arguments it takes.
/// `command_list_*` and `noidle` are part of the connection.
const COMMANDS: &[(&str, usize, usize)] = &[
    ("add", 1, 2),
    ("addid", 1, 2),
    ("albumart", 2, 2),
    ("binarylimit", 1, 1),
    ("channels", 0, 0),
    ("clear", 0, 0),
    ("clearerror", 0, 0),
    ("close", 0, MANY),
    ("commands", 0, 0),
    ("consume", 1, 1),
    ("count", 1, MANY),
    ("crossfade", 1, 1),
    ("currentsong", 0, 0),
    ("decoders", 0, 0),
    ("delete", 1, 1),
    ("deleteid", 1, 1),
    ("disableoutput", 1, 1),
    ("enableoutput", 1, 1),
    ("find", 1, MANY),
    ("findadd", 1, MANY),
    ("getvol", 0, 0),
    ("idle", 0, MANY),
    ("list", 1, MANY),
    ("listall", 0, 1),
    ("listallinfo", 0, 1),
    ("listfiles", 0, 1),
    ("listmounts", 0, 0),
    ("listpartitions", 0, 0),
    ("listplaylist", 1, 2),
    ("listplaylistinfo", 1, 2),
    ("listplaylists", 0, 0),
    ("load", 1, 3),
    ("lsinfo", 0, 1),
    ("move", 2, 2),
    ("moveid", 2, 2),
    ("next", 0, 0),
    ("notcommands", 0, 0),
    ("outputs", 0, 0),
    ("partition", 1, 1),
    ("password", 1, 1),
    ("pause", 0, 1),
    ("ping", 0, 0),
    ("play", 0, 1),
    ("playid", 0, 1),
    ("playlistadd", 2, 3),
    ("playlistclear", 1, 1),
    ("playlistdelete", 2, 2),
    ("playlistfind", 1, MANY),
    ("playlistid", 0, 1),
    ("playlistinfo", 0, 1),
    ("playlistlength", 1, 1),
    ("playlistmove", 3, 3),
    ("playlistsearch", 1, MANY),
    ("plchanges", 1, 2),
    ("plchangesposid", 1, 2),
    ("previous", 0, 0),
    ("protocol", 0, MANY),
    ("random", 1, 1),
    ("readpicture", 2, 2),
    ("rename", 2, 2),
    ("repeat", 1, 1),
    ("replay_gain_mode", 1, 1),
    ("replay_gain_status", 0, 0),
    ("rescan", 0, 1),
    ("rm", 1, 1),
    ("save", 1, 2),
    ("search", 1, MANY),
    ("searchadd", 1, MANY),
    ("searchaddpl", 2, MANY),
    ("searchcount", 1, MANY),
    ("seek", 2, 2),
    ("seekcur", 1, 1),
    ("seekid", 2, 2),
    ("setvol", 1, 1),
    ("shuffle", 0, 1),
    ("single", 1, 1),
    ("stats", 0, 0),
    ("status", 0, 0),
    ("stop", 0, 0),
    ("swap", 2, 2),
    ("swapid", 2, 2),
    ("tagtypes", 0, MANY),
    ("toggleoutput", 1, 1),
    ("update", 0, 1),
    ("urlhandlers", 0, 0),
    ("volume", 1, 1),
];

/// What a client chose for its answers.
pub(super) struct Choices {
    /// The tags it wants in songs.
    tags: TagMask,
    /// Most bytes of a picture in one answer.
    binary_limit: usize,
}

impl Default for Choices {
    fn default() -> Self {
        Choices {
            tags: TagMask::default(),
            // as MPD
            binary_limit: 8192,
        }
    }
}

/// What one command works with.
pub(super) struct Ctx<'a> {
    pub state: &'a AppState,
    /// The top folders of the sources as they are now.
    pub roots: Roots,
    /// See `Choices`.
    pub tags: TagMask,
    pub binary_limit: usize,
    pub out: &'a mut Reply,
}

/// Runs one command. `choices` belongs to the connection, `password`, `idle` and
/// `close` are handled there.
pub(super) async fn dispatch(
    state: &AppState,
    choices: &mut Choices,
    command: &str,
    args: &[String],
    out: &mut Reply,
) -> CmdResult {
    // an old name of `previous`
    let command = match command {
        "prev" => "previous",
        command => command,
    };
    let Some(&(_, least, most)) = COMMANDS.iter().find(|c| c.0 == command) else {
        return Err(ack(Code::Unknown, format!("unknown command \"{command}\"")));
    };
    if !(least..=most).contains(&args.len()) {
        let message = format!("wrong number of arguments for \"{command}\"");
        return Err(bad(message));
    }
    if command == "tagtypes" {
        return tag_types(&mut choices.tags, args, out);
    }
    let ctx = &mut Ctx {
        state,
        roots: Roots::new(&state.sources.list()),
        tags: choices.tags,
        binary_limit: choices.binary_limit,
        out,
    };
    match command {
        "ping" | "clearerror" | "notcommands" | "channels" | "close" | "idle" => Ok(()),
        "commands" => {
            COMMANDS.iter().for_each(|c| ctx.out.pair("command", c.0));
            Ok(())
        }
        "status" => {
            status(state, ctx.out);
            Ok(())
        }
        "stats" => stats(ctx),
        "currentsong" => {
            queue::current_song(ctx);
            Ok(())
        }

        "play" => playback::play(ctx, args).await,
        "playid" => playback::play_id(ctx, args).await,
        "pause" => playback::pause(ctx, args).await,
        "stop" | "next" | "previous" => playback::transport(ctx, command).await,
        "seek" => playback::seek(ctx, args).await,
        "seekid" => playback::seek_id(ctx, args).await,
        "seekcur" => playback::seek_current(ctx, args).await,
        "setvol" => playback::set_volume(ctx, args).await,
        "volume" => playback::change_volume(ctx, args).await,
        "getvol" => playback::get_volume(ctx),
        "repeat" => playback::repeat(ctx, args),
        "single" => playback::single(ctx, args),
        "random" => playback::random(ctx, args),
        "consume" => playback::consume(args),
        "crossfade" => playback::crossfade(ctx, args).await,
        "replay_gain_mode" => playback::set_replay_gain(ctx, args).await,
        "replay_gain_status" => playback::replay_gain_status(ctx),
        "outputs" => playback::outputs(ctx),
        "enableoutput" | "disableoutput" | "toggleoutput" => {
            playback::output(ctx, command, args).await
        }

        "clear" => queue::clear(ctx).await,
        "add" | "addid" => queue::add(ctx, args, command == "addid").await,
        "delete" => queue::delete(ctx, args).await,
        "deleteid" => queue::delete_id(ctx, args).await,
        "move" => queue::move_entries(ctx, args).await,
        "moveid" => queue::move_id(ctx, args).await,
        "swap" => {
            let (a, b) = (number(&args[0])?, number(&args[1])?);
            queue::swap(ctx, a, b).await
        }
        "swapid" => {
            let a = queue::position_of(ctx, &args[0])?;
            let b = queue::position_of(ctx, &args[1])?;
            queue::swap(ctx, a, b).await
        }
        "shuffle" => queue::shuffle(ctx, args).await,
        "playlistinfo" => queue::playlist_info(ctx, args),
        "playlistid" => queue::playlist_id(ctx, args),
        "plchanges" | "plchangesposid" => queue::changes(ctx, args, command == "plchangesposid"),
        "playlistfind" | "playlistsearch" => queue::find(ctx, args, command == "playlistsearch"),

        "find" | "search" => database::find(ctx, args, command == "search"),
        "findadd" | "searchadd" => database::find_add(ctx, args, command == "searchadd"),
        "count" | "searchcount" => database::count(ctx, args, command == "searchcount"),
        "list" => database::list(ctx, args),
        "lsinfo" => database::folder(ctx, args, Listing::Info),
        "listall" => database::folder(ctx, args, Listing::All),
        "listallinfo" => database::folder(ctx, args, Listing::AllInfo),
        "listfiles" => database::folder(ctx, args, Listing::Files),
        "update" | "rescan" => database::update(ctx, args),

        "listplaylists" => {
            playlists::list(ctx);
            Ok(())
        }
        "listplaylist" => playlists::list_songs(ctx, args, false),
        "listplaylistinfo" => playlists::list_songs(ctx, args, true),
        "playlistlength" => playlists::length(ctx, args),
        "load" => playlists::load(ctx, args),
        "save" => playlists::save(ctx, args),
        "rm" => playlists::remove(ctx, args),
        "rename" => playlists::rename(ctx, args),
        "playlistadd" => playlists::add(ctx, args).await,
        "searchaddpl" => playlists::search_add(ctx, args),
        "playlistdelete" => playlists::delete(ctx, args),
        "playlistmove" => playlists::move_songs(ctx, args),
        "playlistclear" => playlists::clear(ctx, args),

        "protocol" => protocol(args),
        "albumart" => covers::picture(ctx, args, false).await,
        "readpicture" => covers::picture(ctx, args, true).await,
        "binarylimit" => match number(&args[0])? {
            0..64 => Err(bad("Value too small")),
            limit => {
                choices.binary_limit = limit;
                Ok(())
            }
        },
        "urlhandlers" => {
            for handler in ["http://", "https://"] {
                ctx.out.pair("handler", handler);
            }
            Ok(())
        }
        "decoders" => {
            ctx.out.pair("plugin", "symphonia");
            AUDIO_EXTENSIONS
                .iter()
                .for_each(|e| ctx.out.pair("suffix", e));
            for mime in [
                "audio/flac",
                "audio/mpeg",
                "audio/mp4",
                "audio/ogg",
                "audio/wav",
            ] {
                ctx.out.pair("mime_type", mime);
            }
            Ok(())
        }
        "listpartitions" => {
            ctx.out.pair("partition", "default");
            Ok(())
        }
        "partition" => match args[0].as_str() {
            "default" => Ok(()),
            _ => Err(ack(Code::NoExist, "partition does not exist")),
        },
        "listmounts" => {
            ctx.out.pair("mount", "");
            Ok(())
        }
        // `password` without a connection to remember it
        _ => Ok(()),
    }
}

fn stats(ctx: &mut Ctx<'_>) -> CmdResult {
    let library = &ctx.state.library;
    let st = library.stats();
    let added = library.shared_tracks().iter().map(|t| t.added_at).max();
    let updated = library.scan_status().finished_at.max(added);
    let uptime = chrono::Utc::now().timestamp() - ctx.state.started_at;
    let playtime = st.playtime_secs.round() as u64;
    ctx.out.pair("artists", st.artists);
    ctx.out.pair("albums", st.albums);
    ctx.out.pair("songs", st.tracks);
    ctx.out.pair("uptime", uptime.max(0));
    ctx.out.pair("db_playtime", playtime);
    ctx.out.pair("db_update", updated.unwrap_or(0));
    ctx.out.pair("playtime", playtime);
    Ok(())
}

/// Auris has no protocol feature to switch.
fn protocol(args: &[String]) -> CmdResult {
    match args.first().map(String::as_str) {
        None | Some("available" | "all" | "clear") => Ok(()),
        Some("enable" | "disable") if args.len() > 1 => Err(bad("Unknown protocol feature")),
        _ => Err(bad("Unknown sub command")),
    }
}

/// `tagtypes [all | clear | enable TAG… | disable TAG… | reset TAG… | available]`
fn tag_types(mask: &mut TagMask, args: &[String], out: &mut Reply) -> CmdResult {
    let named = |names: &[String]| -> CmdResult<Vec<Tag>> {
        if names.is_empty() {
            return Err(bad("Not enough arguments"));
        }
        let mut tags = Vec::new();
        for name in names {
            let named = tag_by_name(name).ok_or_else(|| bad("Unknown tag type"))?;
            // a tag that Auris does not have changes nothing
            tags.extend(named.tag.filter(|&t| tag_name(t) == named.name));
        }
        Ok(tags)
    };
    let list = |out: &mut Reply, mask: TagMask| {
        for tag in Tag::ALL.into_iter().filter(|&t| mask.has(t)) {
            out.pair("tagtype", tag_name(tag));
        }
    };
    match args.first().map(String::as_str) {
        None => list(out, *mask),
        Some("available") => list(out, TagMask::default()),
        Some("all") => *mask = TagMask::default(),
        Some("clear") => *mask = TagMask::none(),
        Some(sub @ ("enable" | "disable")) => {
            let on = sub == "enable";
            named(&args[1..])?.into_iter().for_each(|t| mask.set(t, on));
        }
        Some("reset") => {
            let wanted = named(&args[1..])?;
            *mask = TagMask::none();
            wanted.into_iter().for_each(|t| mask.set(t, true));
        }
        Some(_) => return Err(bad("Unknown sub command")),
    }
    Ok(())
}
