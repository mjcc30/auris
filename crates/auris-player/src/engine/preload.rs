//! Next track opened ahead of time, and its promotion (gapless, crossfade, automix).

use super::*;
use crate::mixer::Handover;

impl Engine {
    /// Preloads the next track when the source position reaches
    /// `duration - crossfade - margin` (crossfade) or `duration - 1 s` (gapless only).
    pub(super) fn maybe_preload(&mut self) {
        if self.pending_next.is_some() {
            return;
        }
        // Automix (#121): preload threshold based on the max automix crossfade.
        let am = self.automix_on.load(Ordering::SeqCst);
        let gapless = self.gapless.load(Ordering::SeqCst);
        let xf_ms = self.fade_ms();
        if !gapless && xf_ms == 0 {
            return;
        }
        if lock::read(&self.state).status != PlayStatus::Playing {
            return;
        }
        // a decoder that has not jumped yet may still say that it ended
        if self.seeks_pending > 0 {
            return;
        }
        let Some(position) = self.mixer.as_ref().and_then(|m| m.position()) else {
            return;
        };
        let rate = self.cur_rate.load(Ordering::SeqCst).max(1);
        let dur = lock::read(&self.state).duration_secs;
        if dur <= 0.0 {
            return; // live stream: no preload
        }
        let total = dur * rate as f64;
        let xf_frames = (xf_ms as f64 / 1000.0) * rate as f64;
        // open/decode margin for the next track
        let threshold = total - xf_frames - rate as f64;
        // the track can end before the length it announced: what is already sent
        // covers the opening of the next one (#1074)
        let ended = self
            .worker
            .as_ref()
            .is_some_and(|w| w.ended.load(Ordering::SeqCst));
        let over = ended && self.pending_skip.is_none() && xf_ms == 0;
        if (position as f64) < threshold && !over {
            return;
        }
        // peek only: the shuffle cursor must not move before the track
        // actually starts (#838)
        let Some((idx, uri)) = self.peek_following() else {
            return;
        };
        // #796: don't retry a preload that was already dropped for this track.
        if self.preload_dropped_uri.as_deref() == Some(uri.as_str()) {
            return;
        }
        // same format only: the crossfade does not resample
        if let Some(cur) = self.cur_spec
            && cur.is_dsd_dop
        {
            return;
        }
        tracing::debug!(
            "engine: préchargement piste suivante #{idx} ({})",
            public_link(&uri)
        );
        let worker = spawn_worker(
            self.sources.clone(),
            uri.clone(),
            self.generation.load(Ordering::SeqCst),
            true,
            self.dsd_pcm(),
        );
        let gain = lock::read(&self.loudness_lookup)
            .as_ref()
            .and_then(|f| f(&uri))
            .unwrap_or(1.0);
        // DSP delegated to CamillaDSP (#82): no internal loudness gain (CamillaDSP handles the level)
        let gain = if self.dsp_external.load(Ordering::SeqCst) {
            1.0
        } else {
            gain
        };
        let _ = worker.cmd_tx.send(WorkerCmd::SetGain(gain));
        if am && xf_ms > 0 {
            // the worker will hold its chunks until the BPM then the tempo_ratio
            let _ = worker.cmd_tx.send(WorkerCmd::SetAutomix);
        }
        self.pending_next = Some(PendingNext {
            worker,
            index: idx,
            uri,
            ready: None,
            queued: None,
        });
    }

    /// Automix guard (#121): if the crossfade start point is reached
    /// while B's BPM has not arrived yet, we finalize with what
    /// we know (bpm_a alone → ratio 1.0).
    pub(super) fn maybe_finalize_pending(&mut self) {
        if !self.automix_on.load(Ordering::SeqCst) {
            return;
        }
        if !self
            .pending_next
            .as_ref()
            .map(|p| p.ready.is_some())
            .unwrap_or(false)
        {
            return;
        }
        let Some(position) = self.mixer.as_ref().and_then(|m| m.position()) else {
            return;
        };
        let rate = self.cur_rate.load(Ordering::SeqCst).max(1);
        let dur = lock::read(&self.state).duration_secs;
        if dur <= 0.0 {
            return;
        }
        let xf_ms = self.automix_max_ms.load(Ordering::SeqCst);
        let xf_frames = (xf_ms as f64 / 1000.0) * rate as f64;
        let start = (dur * rate as f64 - xf_frames).max(0.0) as u64;
        if position >= start {
            self.finalize_pending();
        }
    }

    /// Automix (#121): computes the beat-matched plan (BPM of A and of B),
    /// sends the tempo_ratio to B's worker then promotes B.
    pub(super) fn finalize_pending(&mut self) {
        if !self
            .pending_next
            .as_ref()
            .map(|p| p.ready.is_some())
            .unwrap_or(false)
        {
            return;
        }
        let Some(mut p) = self.pending_next.take() else {
            return;
        };
        let ready = p.ready.take().unwrap();
        let am = self.automix_on.load(Ordering::SeqCst);
        let mut xf_ms = self.fade_ms();
        let mut tempo_ratio = 1.0f64;
        if am && xf_ms > 0 {
            let uri_a = self.pending_uri.clone().unwrap_or_default();
            let (ba, bb) = {
                let m = lock::lock(&self.bpm);
                (m.get(&uri_a).copied(), m.get(&p.uri).copied())
            };
            if let Some(a) = ba {
                let plan = crate::automix::plan_crossfade(a, bb.unwrap_or(a), xf_ms);
                tracing::debug!(
                    "engine: plan automix bpm_a={a:.1} bpm_b={:?} -> xf={} ms ratio={:.4}",
                    bb,
                    plan.xf_ms,
                    plan.tempo_ratio,
                );
                xf_ms = plan.xf_ms;
                tempo_ratio = plan.tempo_ratio;
            }
        }
        let _ = p.worker.cmd_tx.send(WorkerCmd::SetTempoRatio(tempo_ratio));
        self.promote_pending(p, ready.spec, ready.meta, ready.duration, ready.cons, xf_ms);
    }

    /// Messages from the preloaded track's worker (B).
    pub(super) fn handle_pending_msg(&mut self, msg: WorkerMsg) {
        match msg {
            WorkerMsg::Ready {
                spec,
                meta,
                duration,
                cons,
            } => {
                let Some(mut p) = self.pending_next.take() else {
                    return;
                };
                let cur = self.cur_spec;
                let am = self.automix_on.load(Ordering::SeqCst);
                let xf_ms = self.fade_ms();
                let format_compat = cur
                    .map(|c| {
                        c.rate == spec.rate
                            && c.channels == spec.channels
                            && !c.is_dsd_dop
                            && !spec.is_dsd_dop
                    })
                    .unwrap_or(false);
                if !format_compat {
                    // Real format incompatibility: a retry would fail the
                    // same way every tick (~200 ms). Remember the URI so
                    // maybe_preload doesn't loop (#796).
                    self.preload_dropped_uri = Some(p.uri.clone());
                    p.worker.stop();
                    return;
                }
                if lock::read(&self.state).status != PlayStatus::Playing
                    || (xf_ms == 0 && !self.gapless.load(Ordering::SeqCst))
                {
                    // Dropped for a transient reason (pause, or no
                    // crossfade/gapless configured): NO guard, so
                    // maybe_preload can retry after resume and the gapless
                    // transition is preserved (#796). While paused,
                    // maybe_preload returns early on the status check, so
                    // this cannot loop.
                    p.worker.stop();
                    return;
                }
                if am && xf_ms > 0 {
                    // Automix (#121): the Ready is set aside while waiting for
                    // B's BPM; finalize_pending() will do the promotion
                    // (maybe_finalize_pending() as a timing guard).
                    p.ready = Some(Box::new(PendingReady {
                        spec,
                        meta,
                        duration,
                        cons,
                    }));
                    self.pending_next = Some(p);
                    return;
                }
                self.promote_pending(p, spec, meta, duration, cons, xf_ms);
            }
            WorkerMsg::Bpm(bpm) => {
                if let Some(p) = &self.pending_next
                    && let Some(b) = bpm
                {
                    lock::lock(&self.bpm).insert(p.uri.clone(), b);
                }
                if self
                    .pending_next
                    .as_ref()
                    .map(|p| p.ready.is_some())
                    .unwrap_or(false)
                {
                    self.finalize_pending();
                }
            }
            WorkerMsg::Seeked(_) => {}
            WorkerMsg::EndOfTrack | WorkerMsg::Error(_) => {
                if self
                    .pending_next
                    .as_ref()
                    .map(|p| p.ready.is_some())
                    .unwrap_or(false)
                {
                    // B ready but BPM not received: crossfade with what we know
                    self.finalize_pending();
                } else if let Some(p) = self.pending_next.take() {
                    // Preload failed before Ready: remember the URI so
                    // maybe_preload doesn't retry it every tick (#796).
                    // Assumed trade-off: a transient error (e.g. NAS timeout)
                    // is not retried until the track changes; retrying
                    // blindly was the 200 ms loop of #796.
                    self.preload_dropped_uri = Some(p.uri.clone());
                    p.worker.stop();
                }
            }
        }
    }

    /// Promotes the preloaded track B: starts the crossfade (`xf_ms`) towards it and
    /// updates the state, or lets it wait for the end of A (gapless, `xf_ms` = 0).
    /// Called directly (outside automix) or via finalize_pending (automix #121,
    /// beat-matched plan known).
    pub(super) fn promote_pending(
        &mut self,
        p: PendingNext,
        spec: OutputSpec,
        meta: Box<TrackMeta>,
        duration: Option<f64>,
        cons: Cons,
        xf_ms: u64,
    ) {
        if xf_ms == 0 {
            self.queue_next(p, spec, meta, duration, cons);
            return;
        }
        // starts the crossfade. NO generation bump here: the content
        // already buffered in the output ring (end of A) stays valid.
        // The mixer distinguishes A and B via gen_a/gen_b; it is the bump at
        // seek (or at the next start_track) that will purge the old chunks.
        let gen_cur = self.generation.load(Ordering::SeqCst);
        let rate = spec.rate.max(1);
        // a track shorter than the fade fades from its start to its end
        let total = (lock::read(&self.state).duration_secs * rate as f64) as usize;
        let xf_frames = (((xf_ms as f64 / 1000.0) * rate as f64) as usize).min(total);
        let start_at = (total - xf_frames) as u64;
        tracing::debug!(
            "engine: crossfade {xf_ms} ms vers #{} (start_at={start_at}, xf_frames={xf_frames})",
            p.index
        );
        if let Some(m) = &self.mixer {
            if let Some(w) = &self.worker {
                m.send(MixerCmd::Handover(Handover::new(w.ended.clone())));
            }
            m.send(MixerCmd::StartCrossfade {
                cons_b: cons,
                xf_frames,
                channels: spec.channels as usize,
                gen_a: gen_cur,
                gen_b: gen_cur,
                start_at,
                b_ended: p.worker.ended.clone(),
            });
        }
        self.become_current(p, spec, meta, duration, None);
    }

    /// Stops the decoder of the track before this one once the mixer needs it no
    /// more: at once without a fade, at the end of the fade otherwise. Stopped
    /// earlier, it left only what its ring held (#1081).
    pub(super) fn release_faded(&mut self) {
        let fading = self.mixer.as_ref().is_some_and(|m| m.position().is_none());
        if !fading {
            self.stop_faded();
        }
    }

    /// Does not wait for that decoder: in the middle of a slow download, it would
    /// hold a jump or a stop for seconds.
    pub(super) fn stop_faded(&mut self) {
        if let Some(w) = self.fading.take() {
            let _ = w.cmd_tx.send(WorkerCmd::Stop);
        }
    }

    /// The track opened ahead becomes the current one. `heard_from` = frame of
    /// the track that ends where this one starts, when the counters went on from
    /// one to the other (gapless); a crossfade restarts them.
    pub(super) fn become_current(
        &mut self,
        p: PendingNext,
        spec: OutputSpec,
        meta: Box<TrackMeta>,
        duration: Option<f64>,
        heard_from: Option<u64>,
    ) {
        self.preload_dropped_uri = None;
        self.pending_eot = false; // it was about the other track
        // #832: B becomes the current track WITHOUT start_track, so the
        // prepare state must be re-armed here — otherwise prepare_done_uri
        // still holds B's URI and maybe_prepare_next returns early during
        // the whole playback of B: the next track is never prepared
        // (extractions back at preload time).
        self.clear_prepare();
        self.opened = true; // B reached Ready before its promotion
        self.seeks_pending = 0; // B never jumped
        self.stop_faded();
        self.fading = self.worker.replace(p.worker);
        self.release_faded();
        let uri = p.uri.clone();
        self.pending_uri = Some(uri.clone());
        let idx = p.index;
        let queued = lock::read(&self.state).queue.get(idx).cloned();
        let mut track =
            queued.unwrap_or_else(|| crate::track_meta::track_from_uri(&uri, &meta, duration));
        if track.duration_secs.is_none() {
            track.duration_secs = duration.or(meta.duration_secs);
        }
        if meta.format.is_some() {
            track.format = meta.format;
        }
        self.cur_spec = Some(spec);
        self.cur_rate.store(spec.rate as u64, Ordering::SeqCst);
        {
            let mut st = lock::write(&self.state);
            // the UI restarts at 0 on the new track (like Spotify at
            // crossfade start); the audio, for its part, stays continuous
            match heard_from {
                Some(at) => {
                    self.frames_out.fetch_sub(at, Ordering::SeqCst);
                    if let Some(m) = &self.mixer {
                        m.frames_pushed.fetch_sub(at, Ordering::SeqCst);
                    }
                }
                None => self.frames_out.store(0, Ordering::SeqCst),
            }
            st.queue_index = Some(idx);
            st.current = Some(track);
            st.duration_secs = duration.unwrap_or(0.0);
            st.is_live = duration.is_none() && meta.duration_secs.is_none();
            st.stream_title = None;
            st.position_secs = 0.0;
            // stream without tags (line-in #75, raw stream): the
            // decoder spec is authoritative for the format actually played
            st.current_format = meta
                .format
                .or_else(|| Some(crate::spec_format::spec_format(spec)));
        }
        // the promoted track becomes the current step of the shuffle
        // cycle (#838)
        self.sync_shuffle_cursor(idx);
        self.publish();
    }
}

#[cfg(test)]
#[path = "fade_tests.rs"]
mod fade_tests;
