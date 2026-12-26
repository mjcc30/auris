//! Playback, volume, modes and outputs.

use auris_core::{OutputMode, PlayStatus, PlayerState, RepeatMode, StopAfter};

use super::commands::Ctx;
use super::protocol::{CmdResult, Code, ack, bad, number, seconds, switch};
use super::queue::position_of;

fn state(ctx: &Ctx<'_>) -> PlayerState {
    ctx.state.engine.state()
}

async fn settled(ctx: &Ctx<'_>) {
    ctx.state.engine.settled().await;
}

/// The song at `index`, or what `play` alone does: go on.
async fn start(ctx: &Ctx<'_>, index: Option<usize>) {
    let eng = &ctx.state.engine;
    match index {
        Some(i) => eng.play_queue_index(i),
        None if state(ctx).status != PlayStatus::Playing => eng.resume(),
        None => {}
    }
    settled(ctx).await;
}

/// `play [POS]`; -1 is no position.
pub(super) async fn play(ctx: &mut Ctx<'_>, args: &[String]) -> CmdResult {
    let index = match args.first().map(String::as_str) {
        None | Some("-1") => None,
        Some(word) => {
            let i: usize = number(word)?;
            if i >= state(ctx).queue.len() {
                return Err(bad("Bad song index"));
            }
            Some(i)
        }
    };
    start(ctx, index).await;
    Ok(())
}

pub(super) async fn play_id(ctx: &mut Ctx<'_>, args: &[String]) -> CmdResult {
    let index = match args.first().map(String::as_str) {
        None | Some("-1") => None,
        Some(id) => Some(position_of(ctx, id)?),
    };
    start(ctx, index).await;
    Ok(())
}

pub(super) async fn pause(ctx: &mut Ctx<'_>, args: &[String]) -> CmdResult {
    let on = match args.first() {
        Some(word) => switch(word)?,
        None => state(ctx).status != PlayStatus::Paused,
    };
    match on {
        true => ctx.state.engine.pause(),
        false => ctx.state.engine.resume(),
    }
    settled(ctx).await;
    Ok(())
}

pub(super) async fn transport(ctx: &mut Ctx<'_>, command: &str) -> CmdResult {
    let eng = &ctx.state.engine;
    match command {
        "stop" => eng.stop(),
        "next" => eng.next(),
        _ => eng.prev(),
    }
    settled(ctx).await;
    Ok(())
}

/// Jumps in the song at `index`, started when it is not the current one.
async fn seek_in(ctx: &Ctx<'_>, index: usize, secs: f64) {
    if state(ctx).queue_index != Some(index) {
        ctx.state.engine.play_queue_index(index);
    }
    ctx.state.engine.seek(secs);
    settled(ctx).await;
}

pub(super) async fn seek(ctx: &mut Ctx<'_>, args: &[String]) -> CmdResult {
    let index: usize = number(&args[0])?;
    let secs = seconds(&args[1])?;
    if index >= state(ctx).queue.len() {
        return Err(bad("Bad song index"));
    }
    seek_in(ctx, index, secs).await;
    Ok(())
}

pub(super) async fn seek_id(ctx: &mut Ctx<'_>, args: &[String]) -> CmdResult {
    let index = position_of(ctx, &args[0])?;
    let secs = seconds(&args[1])?;
    seek_in(ctx, index, secs).await;
    Ok(())
}

/// `seekcur TIME`; with a sign, from where the song is.
pub(super) async fn seek_current(ctx: &mut Ctx<'_>, args: &[String]) -> CmdResult {
    let word = args[0].as_str();
    let secs = seconds(word)?;
    let st = state(ctx);
    if st.status == PlayStatus::Stopped {
        return Err(ack(Code::PlayerSync, "Not playing"));
    }
    let secs = match word.starts_with(['+', '-']) {
        true => st.position_secs + secs,
        false => secs,
    };
    ctx.state.engine.seek(secs.max(0.0));
    settled(ctx).await;
    Ok(())
}

pub(super) async fn set_volume(ctx: &mut Ctx<'_>, args: &[String]) -> CmdResult {
    let volume: i64 = number(&args[0])?;
    if !(0..=100).contains(&volume) {
        return Err(bad("Invalid volume value"));
    }
    ctx.state.engine.set_volume(volume as u8);
    settled(ctx).await;
    Ok(())
}

/// `volume CHANGE`: up or down from where it is.
pub(super) async fn change_volume(ctx: &mut Ctx<'_>, args: &[String]) -> CmdResult {
    let change: i64 = number(&args[0])?;
    if !(-100..=100).contains(&change) {
        return Err(bad("Invalid volume value"));
    }
    let volume = (i64::from(state(ctx).volume) + change).clamp(0, 100);
    ctx.state.engine.set_volume(volume as u8);
    settled(ctx).await;
    Ok(())
}

pub(super) fn get_volume(ctx: &mut Ctx<'_>) -> CmdResult {
    let volume = state(ctx).volume;
    ctx.out.pair("volume", volume);
    Ok(())
}

/// The `single` mode of MPD.
#[derive(Clone, Copy)]
enum Single {
    Off,
    On,
    Oneshot,
}

fn modes(st: &PlayerState) -> (bool, Single) {
    let single = match (st.repeat, st.stop_after) {
        (RepeatMode::One, _) | (_, StopAfter::Always) => Single::On,
        (_, StopAfter::Once) => Single::Oneshot,
        _ => Single::Off,
    };
    (st.repeat != RepeatMode::Off, single)
}

/// Auris has one repeat mode and a stop after the song: MPD has two switches.
fn set_modes(ctx: &Ctx<'_>, repeat: bool, single: Single) {
    let (repeat, stop) = match (repeat, single) {
        (false, Single::Off) => (RepeatMode::Off, StopAfter::No),
        (true, Single::Off) => (RepeatMode::All, StopAfter::No),
        (true, Single::On) => (RepeatMode::One, StopAfter::No),
        (false, Single::On) => (RepeatMode::Off, StopAfter::Always),
        (false, Single::Oneshot) => (RepeatMode::Off, StopAfter::Once),
        (true, Single::Oneshot) => (RepeatMode::All, StopAfter::Once),
    };
    ctx.state.engine.set_repeat_and_stop(repeat, stop);
}

pub(super) fn repeat(ctx: &mut Ctx<'_>, args: &[String]) -> CmdResult {
    let on = switch(&args[0])?;
    let (_, single) = modes(&state(ctx));
    set_modes(ctx, on, single);
    Ok(())
}

pub(super) fn single(ctx: &mut Ctx<'_>, args: &[String]) -> CmdResult {
    let single = match args[0].as_str() {
        "oneshot" => Single::Oneshot,
        word => match switch(word)? {
            true => Single::On,
            false => Single::Off,
        },
    };
    let (repeat, _) = modes(&state(ctx));
    set_modes(ctx, repeat, single);
    Ok(())
}

pub(super) fn random(ctx: &mut Ctx<'_>, args: &[String]) -> CmdResult {
    ctx.state.engine.set_shuffle(switch(&args[0])?);
    Ok(())
}

/// Auris keeps what it played: only "off" can be asked.
pub(super) fn consume(args: &[String]) -> CmdResult {
    match args[0].as_str() {
        "0" => Ok(()),
        _ => Err(bad("Auris has no consume mode")),
    }
}

/// Changes a playback setting as the web page does, and keeps it.
async fn change_setting(ctx: &Ctx<'_>, change: impl FnOnce(&mut auris_core::PlaybackSettings)) {
    use auris_core::RwLockExt;
    let playback = {
        let mut settings = ctx.state.settings.write_or_recover();
        change(&mut settings.playback);
        settings.playback.clone()
    };
    ctx.state.engine.apply_playback(&playback);
    ctx.state.persist_settings();
    settled(ctx).await;
}

pub(super) async fn crossfade(ctx: &mut Ctx<'_>, args: &[String]) -> CmdResult {
    let secs: u32 = number(&args[0])?;
    if secs > 12 {
        return Err(bad("Auris crossfades 12 seconds at most"));
    }
    change_setting(ctx, |p| p.crossfade_secs = f64::from(secs)).await;
    Ok(())
}

/// The loudness normalization of Auris is a gain per track.
pub(super) async fn set_replay_gain(ctx: &mut Ctx<'_>, args: &[String]) -> CmdResult {
    let on = match args[0].as_str() {
        "off" => false,
        "track" => true,
        _ => return Err(bad("Auris only knows the replay gain modes off and track")),
    };
    change_setting(ctx, |p| p.loudness = on).await;
    Ok(())
}

pub(super) fn replay_gain_status(ctx: &mut Ctx<'_>) -> CmdResult {
    use auris_core::RwLockExt;
    let on = ctx.state.settings.read_or_recover().playback.loudness;
    let mode = if on { "track" } else { "off" };
    ctx.out.pair("replay_gain_mode", mode);
    Ok(())
}

const OUTPUTS: [(OutputMode, &str); 3] = [
    (OutputMode::Local, "DAC (local)"),
    (OutputMode::Browser, "Navigateur (Jouer ici)"),
    (OutputMode::Cast, "Cast (Chromecast)"),
];

pub(super) fn outputs(ctx: &mut Ctx<'_>) -> CmdResult {
    let current = state(ctx).output_mode;
    for (id, (mode, name)) in OUTPUTS.iter().enumerate() {
        ctx.out.pair("outputid", id);
        ctx.out.pair("outputname", name);
        ctx.out.pair("plugin", mode.as_str());
        ctx.out.pair("outputenabled", u8::from(*mode == current));
    }
    Ok(())
}

/// `enableoutput`, `toggleoutput` and `disableoutput`. One output is always
/// active, so disabling does nothing.
pub(super) async fn output(ctx: &mut Ctx<'_>, command: &str, args: &[String]) -> CmdResult {
    let id: usize = number(&args[0])?;
    let Some(&(target, _)) = OUTPUTS.get(id) else {
        return Err(ack(Code::NoExist, "No such audio output"));
    };
    let next = match command {
        "disableoutput" => return Ok(()),
        // already on it: back to the DAC, and from the DAC to the browser
        "toggleoutput" if state(ctx).output_mode == target => match target {
            OutputMode::Local => OutputMode::Browser,
            _ => OutputMode::Local,
        },
        _ => target,
    };
    ctx.state.engine.set_output_mode(next);
    settled(ctx).await;
    Ok(())
}
