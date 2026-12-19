//! Playback, volume, mode, and queue manipulation MPD commands.

use auris_core::{PlayStatus, RepeatMode, Track};

use super::format::{CmdResult, arg, arg_usize, err, song_lines};
use crate::AppState;

pub(super) fn dispatch_playback(
    state: &AppState,
    cmd: &str,
    args: &[String],
    out: &mut String,
) -> Option<CmdResult> {
    let eng = &state.engine;
    Some(match cmd {
        "play" => {
            let st = eng.state();
            match args.first() {
                Some(pos) => {
                    let i = match pos.parse::<usize>() {
                        Ok(i) => i,
                        Err(_) => return Some(Err(err(2, "position entière attendue"))),
                    };
                    if i >= st.queue.len() {
                        return Some(Err(err(50, "pas de chanson à cette position")));
                    }
                    eng.play_queue_index(i);
                }
                None => {
                    if st.status != PlayStatus::Playing {
                        eng.resume();
                    } else if let Some(i) = st.queue_index {
                        eng.play_queue_index(i);
                    }
                }
            }
            Ok(())
        }
        "playid" => {
            let id = match arg(args, 0) {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let st = eng.state();
            let Some(i) = st.queue.iter().position(|t| t.id == id) else {
                return Some(Err(err(50, "pas de chanson avec cet id")));
            };
            eng.play_queue_index(i);
            Ok(())
        }
        "pause" => {
            let st = eng.state();
            let on = match args.first().map(String::as_str) {
                None => st.status != PlayStatus::Paused, // toggle
                Some("1") | Some("true") => true,
                Some("0") | Some("false") => false,
                _ => return Some(Err(err(2, "0 ou 1 attendu"))),
            };
            if on {
                eng.pause();
            } else {
                eng.resume();
            }
            Ok(())
        }
        "stop" => {
            eng.stop();
            Ok(())
        }
        "next" => {
            eng.next();
            Ok(())
        }
        "previous" | "prev" => {
            eng.prev();
            Ok(())
        }
        "seek" => seek_pos(eng, args),
        "seekid" => seek_id(eng, args),
        "seekcur" => seek_cur(eng, args),
        "setvol" | "volume" => set_vol(eng, args),
        "repeat" => match arg(args, 0) {
            Ok("1") => {
                eng.set_repeat(RepeatMode::All);
                Ok(())
            }
            Ok("0") => {
                eng.set_repeat(RepeatMode::Off);
                Ok(())
            }
            Ok(_) => Err(err(2, "0 ou 1 attendu")),
            Err(e) => Err(e),
        },
        "single" => match arg(args, 0) {
            Ok("1") => {
                eng.set_repeat(RepeatMode::One);
                Ok(())
            }
            Ok("0") => {
                eng.set_repeat(RepeatMode::Off);
                Ok(())
            }
            Ok(_) => Err(err(2, "0 ou 1 attendu")),
            Err(e) => Err(e),
        },
        "random" => match arg(args, 0) {
            Ok("1") => {
                eng.set_shuffle(true);
                Ok(())
            }
            Ok("0") => {
                eng.set_shuffle(false);
                Ok(())
            }
            Ok(_) => Err(err(2, "0 ou 1 attendu")),
            Err(e) => Err(e),
        },
        "consume" => Ok(()), // mode not handled in v1, accepted
        "clear" => {
            eng.clear_queue();
            Ok(())
        }
        "add" | "addid" => add_track(eng, cmd, args, out),
        "delete" => delete_pos(eng, args),
        "deleteid" => delete_id(eng, args),
        "move" => move_pos(eng, args),
        "moveid" => move_id(eng, args),
        "playlistinfo" => {
            let st = eng.state();
            let range = args.first().map(String::as_str);
            for (i, t) in st.queue.iter().enumerate() {
                if let Some(r) = range {
                    // MPD range form "start:end" (end excluded, -1 = end)
                    if let Some((a, b)) = r.split_once(':') {
                        let a: i64 = a.parse().unwrap_or(0);
                        let b: i64 = b.parse().unwrap_or(-1);
                        let (a, b) = (
                            a.max(0) as usize,
                            if b < 0 { st.queue.len() } else { b as usize },
                        );
                        if i < a || i >= b {
                            continue;
                        }
                    } else if let Ok(a) = r.parse::<usize>()
                        && i != a
                    {
                        continue;
                    }
                }
                song_lines(t, i, out);
            }
            Ok(())
        }
        "plchanges" | "plchangesposid" => {
            let st = eng.state();
            for (i, t) in st.queue.iter().enumerate() {
                song_lines(t, i, out);
            }
            Ok(())
        }
        _ => return None,
    })
}

fn seek_pos(eng: &auris_player::PlayerEngine, args: &[String]) -> CmdResult {
    let pos = arg_usize(args, 0)?;
    let secs: f64 = arg(args, 1)?
        .parse()
        .map_err(|_| err(2, "position en secondes attendue"))?;
    let st = eng.state();
    if pos >= st.queue.len() {
        return Err(err(50, "pas de chanson à cette position"));
    }
    eng.play_queue_index(pos);
    eng.seek(secs);
    Ok(())
}

fn seek_id(eng: &auris_player::PlayerEngine, args: &[String]) -> CmdResult {
    let id = arg(args, 0)?;
    let secs: f64 = arg(args, 1)?
        .parse()
        .map_err(|_| err(2, "position en secondes attendue"))?;
    let st = eng.state();
    let Some(i) = st.queue.iter().position(|t| t.id == id) else {
        return Err(err(50, "pas de chanson avec cet id"));
    };
    eng.play_queue_index(i);
    eng.seek(secs);
    Ok(())
}

fn seek_cur(eng: &auris_player::PlayerEngine, args: &[String]) -> CmdResult {
    // seekcur <seconds>; "+"/"-" prefix = relative to the current
    // position (used notably by Music Assistant).
    let raw = arg(args, 0)?;
    let parsed = |s: &str| s.parse::<f64>().map_err(|_| err(2, "secondes attendues"));
    let st = eng.state();
    let secs = if let Some(r) = raw.strip_prefix('+') {
        st.position_secs + parsed(r)?
    } else if let Some(r) = raw.strip_prefix('-') {
        st.position_secs - parsed(r)?
    } else {
        parsed(raw)?
    };
    let max = if st.duration_secs > 0.0 {
        st.duration_secs
    } else {
        f64::MAX
    };
    eng.seek(secs.clamp(0.0, max));
    Ok(())
}

fn set_vol(eng: &auris_player::PlayerEngine, args: &[String]) -> CmdResult {
    let v: i64 = arg(args, 0)?
        .parse()
        .map_err(|_| err(2, "volume 0-100 attendu"))?;
    if !(0..=100).contains(&v) {
        return Err(err(2, "volume 0-100 attendu"));
    }
    eng.set_volume(v as u8);
    Ok(())
}

fn add_track(
    eng: &auris_player::PlayerEngine,
    cmd: &str,
    args: &[String],
    out: &mut String,
) -> CmdResult {
    let uri = arg(args, 0)?;
    let src_id = uri
        .strip_prefix("src://")
        .and_then(|r| r.split('/').next())
        .unwrap_or("")
        .to_string();
    let t = Track::new(uri.to_string(), src_id);
    if cmd == "addid" {
        out.push_str(&format!("Id: {}\n", t.id));
    }
    eng.enqueue(t);
    Ok(())
}

fn delete_pos(eng: &auris_player::PlayerEngine, args: &[String]) -> CmdResult {
    let pos = arg_usize(args, 0)?;
    let st = eng.state();
    if pos >= st.queue.len() {
        return Err(err(50, "index hors file"));
    }
    eng.remove_queue_item(pos);
    Ok(())
}

fn delete_id(eng: &auris_player::PlayerEngine, args: &[String]) -> CmdResult {
    let id = arg(args, 0)?;
    let st = eng.state();
    let Some(i) = st.queue.iter().position(|t| t.id == id) else {
        return Err(err(50, "id inconnu"));
    };
    eng.remove_queue_item(i);
    Ok(())
}

fn move_pos(eng: &auris_player::PlayerEngine, args: &[String]) -> CmdResult {
    let from = arg_usize(args, 0)?;
    let to = arg_usize(args, 1)?;
    let st = eng.state();
    if from >= st.queue.len() || to >= st.queue.len() {
        return Err(err(50, "index hors file"));
    }
    eng.move_queue_item(from, to);
    Ok(())
}

fn move_id(eng: &auris_player::PlayerEngine, args: &[String]) -> CmdResult {
    let id = arg(args, 0)?;
    let to = arg_usize(args, 1)?;
    let st = eng.state();
    let Some(from) = st.queue.iter().position(|t| t.id == id) else {
        return Err(err(50, "id inconnu"));
    };
    if to >= st.queue.len() {
        return Err(err(50, "index hors file"));
    }
    eng.move_queue_item(from, to);
    Ok(())
}
