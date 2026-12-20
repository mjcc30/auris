//! MPD response formatting, argument parsing, and status serialization.

use auris_core::{PlayStatus, RepeatMode, Track};

use crate::AppState;

pub(super) type CmdResult = Result<(), (u32, String)>;

pub(super) fn err(code: u32, msg: impl Into<String>) -> (u32, String) {
    (code, msg.into())
}

pub(super) fn arg(args: &[String], i: usize) -> Result<&str, (u32, String)> {
    args.get(i)
        .map(String::as_str)
        .ok_or_else(|| err(2, "nombre d'arguments incorrect"))
}

pub(super) fn arg_usize(args: &[String], i: usize) -> Result<usize, (u32, String)> {
    arg(args, i)?
        .parse()
        .map_err(|_| err(2, "argument entier attendu"))
}

/// MPD-style "song" entry for a queue track.
pub(super) fn song_lines(t: &Track, pos: usize, out: &mut String) {
    out.push_str(&format!("file: {}\n", esc(&t.uri)));
    if !t.title.is_empty() {
        out.push_str(&format!("Title: {}\n", esc(&t.title)));
    }
    if !t.artist.is_empty() {
        out.push_str(&format!("Artist: {}\n", esc(&t.artist)));
    }
    if !t.album.is_empty() {
        out.push_str(&format!("Album: {}\n", esc(&t.album)));
    }
    if let Some(y) = t.year {
        out.push_str(&format!("Date: {y}\n"));
    }
    if let Some(g) = &t.genre {
        out.push_str(&format!("Genre: {}\n", esc(g)));
    }
    if let Some(n) = t.track_number {
        out.push_str(&format!("Track: {n}\n"));
    }
    if let Some(d) = t.duration_secs {
        out.push_str(&format!("Time: {}\n", d.round() as u64));
        out.push_str(&format!("duration: {d:.3}\n"));
    }
    out.push_str(&format!("Pos: {pos}\nId: {}\n", t.id));
}

/// Minimal MPD escaping (`"` and `\\` are escaped; stays UTF-8).
pub(super) fn esc(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

pub(super) fn status_lines(state: &AppState, out: &mut String) {
    let st = state.engine.state();
    let repeat = match st.repeat {
        RepeatMode::Off => 0,
        RepeatMode::All => 1,
        RepeatMode::One => 0, // `single` carries repeat-one
    };
    let single = match st.repeat {
        RepeatMode::One => 1,
        _ => 0,
    };
    out.push_str(&format!("volume: {}\n", st.volume));
    out.push_str(&format!("repeat: {repeat}\n"));
    out.push_str(&format!("random: {}\n", u8::from(st.shuffle)));
    out.push_str(&format!("single: {single}\n"));
    out.push_str("consume: 0\n");
    out.push_str(&format!("playlist: {}\n", st.queue.len()));
    out.push_str(&format!("playlistlength: {}\n", st.queue.len()));
    out.push_str("mixrampdb: 0.000000\n");
    let state_str = match st.status {
        PlayStatus::Playing => "play",
        PlayStatus::Paused => "pause",
        PlayStatus::Stopped => "stop",
    };
    out.push_str(&format!("state: {state_str}\n"));
    if let Some(i) = st.queue_index {
        out.push_str(&format!("song: {i}\n"));
        if let Some(t) = st.queue.get(i) {
            out.push_str(&format!("songid: {}\n", t.id));
        }
        let dur = st.duration_secs;
        out.push_str(&format!(
            "time: {}:{}\n",
            st.position_secs.round() as u64,
            dur.round() as u64
        ));
        out.push_str(&format!("elapsed: {:.3}\n", st.position_secs));
        out.push_str(&format!("duration: {dur:.3}\n"));
        if let Some(f) = &st.current_format {
            let fmt = match f {
                auris_core::AudioFormat::Pcm {
                    sample_rate,
                    bits,
                    channels,
                    ..
                } => Some((*sample_rate, *bits as u32, *channels as u32)),
                auris_core::AudioFormat::Dsd {
                    sample_rate,
                    channels,
                } => Some((*sample_rate, 1, *channels as u32)),
                // parameters unknown without opening (#833): no audio line
                auris_core::AudioFormat::CodecOnly { .. } => None,
            };
            if let Some((sr, bits, ch)) = fmt {
                out.push_str(&format!("audio: {sr}:{bits}:{ch}\n"));
            }
        }
        if let Some(n) = next_index_of(&st) {
            out.push_str(&format!("nextsong: {n}\n"));
            if let Some(t) = st.queue.get(n) {
                out.push_str(&format!("nextsongid: {}\n", t.id));
            }
        }
    }
}

fn next_index_of(st: &auris_core::PlayerState) -> Option<usize> {
    let i = st.queue_index?;
    if i + 1 < st.queue.len() {
        Some(i + 1)
    } else if st.repeat == RepeatMode::All && !st.queue.is_empty() {
        Some(0)
    } else {
        None
    }
}

pub(super) fn uptime(state: &AppState) -> u64 {
    let now = chrono::Utc::now().timestamp();
    now.saturating_sub(state.started_at).max(0) as u64
}
