//! Change of track without a gap (#1074) or with a fade (#1078): the next track
//! waits in the mixer until the current one is over, or fades out, and becomes
//! the current one when the listener reaches it. Jumps live here too: they must
//! come back from a next track already sent.

use super::*;
use crate::mixer::Handover;

/// What the state will show once the next track is heard.
pub(in crate::engine) struct Queued {
    handover: Arc<Handover>,
    spec: OutputSpec,
    meta: Box<TrackMeta>,
    duration: Option<f64>,
    /// The end of the current track is mixed with the start of this one.
    fades: bool,
    tempo: f64,
}

/// Longest wait of the engine loop between two polls.
const TICK: Duration = Duration::from_millis(200);

impl Engine {
    /// Crossfade asked for, in ms (0 = none). A track repeated alone has none.
    pub(super) fn fade_ms(&self) -> u64 {
        if lock::read(&self.state).repeat == RepeatMode::One {
            0
        } else if self.automix_on.load(Ordering::SeqCst) {
            self.automix_max_ms.load(Ordering::SeqCst)
        } else {
            self.crossfade_ms.load(Ordering::SeqCst)
        }
    }

    /// Track that follows by itself, without moving the shuffle cycle.
    pub(super) fn peek_following(&mut self) -> Option<(usize, String)> {
        if self.stops_after_this() {
            return None;
        }
        let repeated = {
            let st = lock::read(&self.state);
            (st.repeat == RepeatMode::One).then_some(st.queue_index)
        };
        let index = match repeated {
            Some(index) => index,
            None => self.peek_next_index(),
        }?;
        let st = lock::read(&self.state);
        st.queue.get(index).map(|t| (index, t.uri.clone()))
    }

    /// The next track is opened: the mixer starts it after the last frame of the
    /// current one, or `xf_ms` before it. Nothing changes for the listener yet.
    pub(super) fn queue_next(
        &mut self,
        mut p: PendingNext,
        ready: PendingReady,
        xf_ms: u64,
        tempo: f64,
    ) {
        let (Some(mixer), Some(worker)) = (&self.mixer, &self.worker) else {
            p.worker.stop();
            return;
        };
        let PendingReady {
            spec,
            meta,
            duration,
            cons,
        } = ready;
        tracing::debug!("engine: #{} follows, fade of {xf_ms} ms", p.index);
        let handover = Handover::new(worker.ended.clone());
        let channels = spec.channels as usize;
        if xf_ms == 0 {
            mixer.send(MixerCmd::PlayNext {
                cons,
                channels,
                handover: handover.clone(),
            });
        } else {
            let rate = f64::from(spec.rate);
            let secs = lock::read(&self.state).duration_secs;
            let total = (secs * rate) as usize;
            // half of the shorter track at most: longer, a short next track ended
            // before the fade and took the end of this one with it (#1141)
            let next = duration
                .filter(|d| *d > 0.0)
                .map_or(f64::MAX, |d| d * tempo);
            let fade = (xf_ms as f64 / 1000.0).min(secs.min(next) / 2.0);
            // 0 would replace this track at once
            let xf_frames = ((fade * rate) as usize).max(1);
            // no bump: the end of the current track, already sent, stays valid
            let generation = self.generation.load(Ordering::SeqCst);
            mixer.send(MixerCmd::Handover(handover.clone()));
            mixer.send(MixerCmd::StartCrossfade {
                cons_b: cons,
                xf_frames,
                channels,
                gen_a: generation,
                gen_b: generation,
                start_at: total.saturating_sub(xf_frames) as u64,
                b_ended: p.worker.ended.clone(),
            });
        }
        p.queued = Some(Queued {
            handover,
            spec,
            meta,
            duration,
            fades: xf_ms > 0,
            tempo,
        });
        self.pending_next = Some(p);
        // the current track failed near its end: this one follows it
        self.pending_skip = None;
    }

    pub(super) fn next_is_queued(&self) -> bool {
        self.queued().is_some()
    }

    /// The current track is over: true when the next one must be started from
    /// here. One still opening follows by itself: giving it up only to open it
    /// again made the silence longer.
    pub(super) fn must_advance(&mut self) -> bool {
        if !self.pending_eot
            || self.next_is_queued()
            || lock::read(&self.state).status == PlayStatus::Paused
        {
            return false;
        }
        let following = self.peek_following();
        let opening = self
            .pending_next
            .as_ref()
            .is_some_and(|p| following.is_some_and(|(_, uri)| uri == p.uri));
        !opening
            && self
                .mixer
                .as_ref()
                .is_none_or(|m| m.drained.load(Ordering::SeqCst))
    }

    fn queued(&self) -> Option<&Queued> {
        self.pending_next.as_ref().and_then(|p| p.queued.as_ref())
    }

    /// Follows the track that waits: drops it if the list changed, shows it once
    /// it is heard.
    pub(super) fn follow_queued(&mut self) {
        if !self.next_is_queued() {
            return;
        }
        let following = self.peek_following();
        let heard = self.frames_out.load(Ordering::SeqCst);
        let Some(p) = &mut self.pending_next else {
            return;
        };
        let taken = p.queued.as_ref().and_then(|q| q.handover.taken_at());
        let fades = p.queued.as_ref().is_some_and(|q| q.fades);
        match following {
            Some((index, uri)) if uri == p.uri => p.index = index,
            _ => {
                // when a fade starts, the current track is not over
                let past_the_end = !fades && taken.is_some_and(|at| heard >= at);
                if past_the_end {
                    self.advance_after_eot();
                } else if self.drop_next() {
                    // The start of the other track is already on its way to the
                    // output: the end of this one is sent again without it.
                    let rate = self.cur_rate.load(Ordering::SeqCst).max(1);
                    self.jump(heard as f64 / rate as f64, false);
                }
                return;
            }
        }
        let Some(at) = taken else { return };
        // one that gives no sound at all must not wait to be heard
        let silent = p.worker.ended.load(Ordering::SeqCst);
        if heard > at || (heard == at && silent) {
            self.show_queued(at);
        }
    }

    /// The listener is `at` frames after the start of the track that ends: the
    /// next one becomes the current track.
    fn show_queued(&mut self, at: u64) {
        let Some(mut p) = self.pending_next.take() else {
            return;
        };
        let Some(q) = p.queued.take() else { return };
        self.become_current(p, q.spec, q.meta, q.duration, q.tempo, Some(at));
    }

    /// Gives up the next track, whether it is still opening, waiting or already
    /// sent. True = already sent: the caller must jump, to remove its sound.
    pub(super) fn drop_next(&mut self) -> bool {
        let Some(p) = self.pending_next.take() else {
            return false;
        };
        let mut sent = false;
        if let (Some(q), Some(m)) = (&p.queued, &self.mixer) {
            sent = !q.handover.cancel();
            m.send(MixerCmd::BackToCurrent);
        }
        p.worker.leave();
        sent
    }

    /// Jump asked by the listener.
    pub(super) fn seek(&mut self, secs: f64) {
        // a live stream has no fixed position: seek ignored
        let (live, dur) = {
            let st = lock::read(&self.state);
            (st.is_live, st.duration_secs)
        };
        if live {
            return;
        }
        let secs = secs.max(0.0).min(if dur > 0.0 { dur } else { f64::MAX });
        // the jump breaks the change of track being prepared
        self.drop_next();
        self.jump(secs, true);
        self.publish();
    }

    /// Moves the current track to `secs`. `flush` = silence what the page of
    /// "Play here" still holds: not when the sound goes on from where it is.
    pub(super) fn jump(&mut self, secs: f64, flush: bool) {
        self.pending_eot = false;
        self.stop_faded(); // the mixer drops its end
        let rate = self.cur_rate.load(Ordering::SeqCst).max(1);
        let frames = (secs * rate as f64) as u64;
        if let Some(m) = &self.mixer {
            m.send(MixerCmd::CancelCrossfade);
            // the chunks still buffered (old generation) are purged by the mixer
            // and the callback
            self.generation.fetch_add(1, Ordering::SeqCst);
        } else {
            // not opened yet: the track will start from there
            self.seek_after_ready = Some(secs);
        }
        if flush {
            self.flush_browser();
        }
        {
            let mut st = lock::write(&self.state);
            self.frames_out.store(frames, Ordering::SeqCst);
            st.position_secs = secs;
        }
        if let Some(m) = &self.mixer {
            m.send(MixerCmd::SetCount(frames));
            // last: every counter is right before the first new frame
            self.seek_worker(secs);
        }
    }

    /// Sends the decoder to `secs`; its `Seeked` ends the wait.
    pub(super) fn seek_worker(&mut self, secs: f64) {
        if let Some(w) = &self.worker {
            let generation = self.generation.load(Ordering::SeqCst);
            // the file knows nothing of the stretch of automix
            let _ = w
                .cmd_tx
                .send(WorkerCmd::Seek(secs / self.tempo, generation));
            self.seeks_pending += 1;
        }
    }

    /// Wait before the next poll: until the queued track is heard, if it is near.
    pub(super) fn tick(&self) -> Duration {
        let Some(at) = self.queued().and_then(|q| q.handover.taken_at()) else {
            return TICK;
        };
        if lock::read(&self.state).status != PlayStatus::Playing {
            return TICK;
        }
        let rate = self.cur_rate.load(Ordering::SeqCst).max(1);
        let left = at.saturating_sub(self.frames_out.load(Ordering::SeqCst));
        Duration::from_millis(left * 1000 / rate).clamp(Duration::from_millis(10), TICK)
    }
}

impl PlayerEngine {
    pub fn seek(&self, secs: f64) {
        self.send(Command::Seek(secs));
    }

    /// Grows each time the sound leaves its course: another track, a jump, a
    /// stop. Tells a seek from the clock that goes on (#1096).
    pub fn jumps(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }
}

#[cfg(test)]
use crate::output::Cons;

#[cfg(test)]
#[path = "gapless_tests.rs"]
mod tests;
