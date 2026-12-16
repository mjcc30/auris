//! MPD command dispatch for session metadata, library, sources, and outputs.

use auris_core::{OutputMode, Track};

use super::format::{CmdResult, arg, err, esc, song_lines, status_lines, uptime};
use super::playback::dispatch_playback;
use crate::AppState;

pub(super) async fn dispatch(
    state: &AppState,
    cmd: &str,
    args: &[String],
    out: &mut String,
) -> CmdResult {
    if let Some(res) = dispatch_playback(state, cmd, args, out) {
        return res;
    }
    let eng = &state.engine;
    match cmd {
        "ping" | "noidle" | "close" | "notcommands" | "urlhandlers" => Ok(()),
        "commands" => {
            for c in COMMANDS {
                out.push_str(&format!("command: {c}\n"));
            }
            Ok(())
        }
        "tagtypes" => {
            for t in ["Artist", "Album", "Title", "Track", "Genre", "Date"] {
                out.push_str(&format!("tagtype: {t}\n"));
            }
            Ok(())
        }
        "status" => {
            status_lines(state, out);
            Ok(())
        }
        "currentsong" => {
            let st = eng.state();
            if let (Some(i), Some(t)) = (
                st.queue_index,
                st.current
                    .as_ref()
                    .or(st.queue.get(st.queue_index.unwrap_or(0))),
            ) {
                song_lines(t, i, out);
            }
            Ok(())
        }
        "stats" => {
            let st = state.library.stats();
            out.push_str(&format!("artists: {}\n", st.artists));
            out.push_str(&format!("albums: {}\n", st.albums));
            out.push_str(&format!("songs: {}\n", st.tracks));
            out.push_str(&format!("uptime: {}\n", uptime(state)));
            out.push_str(&format!("playtime: {}\n", st.playtime_secs.round() as u64));
            out.push_str(&format!(
                "db_playtime: {}\n",
                st.playtime_secs.round() as u64
            ));
            Ok(())
        }
        "listplaylists" => {
            for p in state.library.playlists() {
                out.push_str(&format!("playlist: {}\n", esc(&p.name)));
            }
            Ok(())
        }
        "listplaylist" => {
            let name = arg(args, 0)?;
            let pls = state.library.playlists();
            let Some(p) = pls.into_iter().find(|p| p.name == name) else {
                return Err(err(50, "playlist inconnue"));
            };
            for id in &p.track_ids {
                if let Some(t) = state.library.track(id) {
                    out.push_str(&format!("file: {}\n", esc(&t.uri)));
                }
            }
            Ok(())
        }
        "listplaylistinfo" => {
            let name = arg(args, 0)?;
            let pls = state.library.playlists();
            let Some(p) = pls.into_iter().find(|p| p.name == name) else {
                return Err(err(50, "playlist inconnue"));
            };
            let mut pos = 0;
            for id in &p.track_ids {
                if let Some(t) = state.library.track(id) {
                    song_lines(&t, pos, out);
                    pos += 1;
                }
            }
            Ok(())
        }
        "load" => {
            let name = arg(args, 0)?;
            let pls = state.library.playlists();
            let Some(p) = pls.into_iter().find(|p| p.name == name) else {
                return Err(err(50, "playlist inconnue"));
            };
            let tracks: Vec<Track> = p
                .track_ids
                .iter()
                .filter_map(|id| state.library.track(id))
                .collect();
            if tracks.is_empty() {
                return Err(err(50, "playlist vide"));
            }
            eng.clear_queue();
            eng.play_queue(tracks, 0);
            Ok(())
        }
        "lsinfo" => {
            let uri = args.first().map(String::as_str).unwrap_or("");
            if uri.is_empty() {
                for s in state.sources.list() {
                    out.push_str(&format!("directory: {}\n", esc(&s.name)));
                }
            } else {
                let entries = state
                    .sources
                    .browse(uri)
                    .await
                    .map_err(|e| err(50, format!("browse: {e}")))?;
                for e in entries {
                    if e.is_dir {
                        out.push_str(&format!("directory: {}\n", esc(&e.name)));
                    } else if e.is_audio {
                        let t = Track::new(e.uri.clone(), String::new());
                        song_lines(&t, 0, out);
                    }
                }
            }
            Ok(())
        }
        "list" => {
            let what = arg(args, 0)?.to_lowercase();
            match what.as_str() {
                "artist" => {
                    for a in state.library.artists() {
                        out.push_str(&format!("Artist: {}\n", esc(&a.name)));
                    }
                }
                "album" => {
                    for a in state.library.albums() {
                        out.push_str(&format!("Album: {}\n", esc(&a.title)));
                    }
                }
                "genre" => {
                    for g in state.library.genres() {
                        out.push_str(&format!("Genre: {}\n", esc(&g.name)));
                    }
                }
                _ => return Err(err(2, "type list non supporté (artist|album|genre)")),
            }
            Ok(())
        }
        "find" | "search" => {
            // find <type> <value…>; search = partial match (like find in v1)
            let what = arg(args, 0)?.to_lowercase();
            let query = args.get(1..).map(|a| a.join(" ")).unwrap_or_default();
            let res = state.library.search_grouped(&query, None);
            match what.as_str() {
                "artist" => {
                    for a in res.artists.items {
                        out.push_str(&format!("Artist: {}\n", esc(&a.name)));
                    }
                }
                "album" => {
                    for a in res.albums.items {
                        out.push_str(&format!("Album: {}\n", esc(&a.title)));
                    }
                }
                "title" | "filename" | "file" => {
                    for t in res.tracks.items {
                        song_lines(&t, 0, out);
                    }
                }
                _ => return Err(err(2, "type find non supporté (artist|album|title)")),
            }
            Ok(())
        }
        "outputs" => {
            let st = eng.state();
            out.push_str("outputid: 0\noutputname: DAC (local)\n");
            out.push_str(&format!(
                "outputenabled: {}\n",
                u8::from(st.output_mode == OutputMode::Local)
            ));
            out.push_str("outputid: 1\noutputname: Navigateur (Jouer ici)\n");
            out.push_str(&format!(
                "outputenabled: {}\n",
                u8::from(st.output_mode == OutputMode::Browser)
            ));
            out.push_str("outputid: 2\noutputname: Cast (Chromecast)\n");
            out.push_str(&format!(
                "outputenabled: {}\n",
                u8::from(st.output_mode == OutputMode::Cast)
            ));
            Ok(())
        }
        "enableoutput" => {
            let id: u32 = arg(args, 0)?
                .parse()
                .map_err(|_| err(2, "outputid attendu"))?;
            eng.set_output_mode(match id {
                0 => OutputMode::Local,
                1 => OutputMode::Browser,
                2 => OutputMode::Cast,
                _ => return Err(err(50, "outputid inconnu")),
            });
            Ok(())
        }
        "disableoutput" => Ok(()),
        "toggleoutput" => {
            let id: u32 = arg(args, 0)?
                .parse()
                .map_err(|_| err(2, "outputid attendu"))?;
            let target = match id {
                0 => OutputMode::Local,
                1 => OutputMode::Browser,
                2 => OutputMode::Cast,
                _ => return Err(err(50, "outputid inconnu")),
            };
            let st = eng.state();
            // toggle: enable the requested output; if already on it, fall
            // back to local (and local toggles to the browser)
            let next = if st.output_mode == target {
                match target {
                    OutputMode::Local => OutputMode::Browser,
                    _ => OutputMode::Local,
                }
            } else {
                target
            };
            eng.set_output_mode(next);
            Ok(())
        }
        "idle" => Ok(()), // v1: no push notification
        other => Err(err(5, format!("commande inconnue \"{other}\""))),
    }
}

pub(super) const COMMANDS: &[&str] = &[
    "password",
    "ping",
    "close",
    "commands",
    "notcommands",
    "tagtypes",
    "urlhandlers",
    "status",
    "currentsong",
    "stats",
    "play",
    "playid",
    "pause",
    "stop",
    "next",
    "previous",
    "seek",
    "seekid",
    "seekcur",
    "setvol",
    "volume",
    "repeat",
    "random",
    "single",
    "consume",
    "clear",
    "add",
    "addid",
    "delete",
    "deleteid",
    "move",
    "moveid",
    "playlistinfo",
    "plchanges",
    "plchangesposid",
    "listplaylists",
    "listplaylist",
    "listplaylistinfo",
    "load",
    "lsinfo",
    "list",
    "find",
    "search",
    "outputs",
    "enableoutput",
    "disableoutput",
    "toggleoutput",
    "idle",
    "noidle",
];
