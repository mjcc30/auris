//! Next track opened ahead of time, and its promotion (gapless, crossfade, automix).

use auris_core::SourceKind;

use super::*;

/// How long before its turn the next track is opened.
const LEAD_SECS: f64 = 1.0;

/// The same for a track that comes from a server, which answers several requests
/// before the first sound: 4.5 s from archive.org, 6 s for YouTube on a
/// Raspberry Pi (#1141).
const FAR_LEAD_SECS: f64 = 10.0;

impl Engine {
    /// A sound card is not opened early: what it hears would be played late.
    fn lead_secs(&self, uri: &str) -> f64 {
        let source = auris_sources::parse_src_uri(uri).and_then(|(id, _)| self.sources.get(&id));
        match source.map(|s| s.kind) {
            Some(SourceKind::Local { .. } | SourceKind::Usb { .. } | SourceKind::LineIn { .. }) => {
                LEAD_SECS
            }
            _ => FAR_LEAD_SECS,
        }
    }

    /// Preloads the next track, one at a time, when the source position reaches
    /// `duration - crossfade - lead`.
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
        let left = (total - xf_frames - position as f64) / rate as f64;
        // the track can end before the length it announced: what is already sent
        // covers the opening of the next one (#1074)
        let ended = self
            .worker
            .as_ref()
            .is_some_and(|w| w.ended.load(Ordering::SeqCst));
        let over = ended && self.pending_skip.is_none() && xf_ms == 0;
        if left > FAR_LEAD_SECS && !over {
            return;
        }
        // peek only: the shuffle cursor must not move before the track
        // actually starts (#838)
        let Some((idx, uri)) = self.peek_following() else {
            return;
        };
        if left > self.lead_secs(&uri) && !over {
            return;
        }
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
        let xf_ms = self.fade_ms(); // automix may be switched off since
        let xf_frames = (xf_ms as f64 / 1000.0) * rate as f64;
        let start = (dur * rate as f64 - xf_frames).max(0.0) as u64;
        // a track shorter than announced ends before
        if position >= start || self.pending_eot {
            self.finalize_pending(false);
        }
    }

    /// Automix (#121): computes the beat-matched plan (BPM of A and of B),
    /// sends the tempo_ratio to B's worker then promotes B. `analysed` = B's
    /// worker sent its BPM and waits for the ratio: earlier, the ratio ends the
    /// hold, without stretch (#1082).
    pub(super) fn finalize_pending(&mut self, analysed: bool) {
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
                (
                    m.get(&uri_a).copied(),
                    m.get(&p.uri).copied().filter(|_| analysed),
                )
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
        self.promote_pending(p, *ready, xf_ms, tempo_ratio);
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
                    .unwrap_or(false)
                    && self
                        .output
                        .as_ref()
                        .is_none_or(|o| o.keeps_depth(spec.bits));
                if !format_compat {
                    // Real format incompatibility: a retry would fail the
                    // same way every tick (~200 ms). Remember the URI so
                    // maybe_preload doesn't loop (#796).
                    self.preload_dropped_uri = Some(p.uri.clone());
                    p.worker.stop();
                    return;
                }
                // opened during a pause, it waits: it would be downloaded again
                // after it (#1141)
                if lock::read(&self.state).status == PlayStatus::Stopped
                    || (xf_ms == 0 && !self.gapless.load(Ordering::SeqCst))
                {
                    // Dropped for a transient reason (no crossfade/gapless
                    // configured): NO guard, so maybe_preload can retry (#796).
                    p.worker.stop();
                    return;
                }
                let ready = PendingReady {
                    spec,
                    meta,
                    duration,
                    cons,
                };
                if am && xf_ms > 0 {
                    // Automix (#121): the Ready is set aside while waiting for
                    // B's BPM; finalize_pending() will do the promotion
                    // (maybe_finalize_pending() as a timing guard).
                    p.ready = Some(Box::new(ready));
                    self.pending_next = Some(p);
                    return;
                }
                self.promote_pending(p, ready, xf_ms, 1.0);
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
                    self.finalize_pending(true);
                }
            }
            WorkerMsg::Seeked(_) => {}
            WorkerMsg::EndOfTrack | WorkerMsg::Error(_) => {
                if let Some(p) = self.pending_next.take() {
                    // Preload failed before Ready, or while automix analysed it
                    // (it plays without a fade then, #1082): remember the URI so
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

    /// Gives the preloaded track B to the mixer, which starts it at the end of A,
    /// or `xf_ms` before with a fade. `tempo` = ratio of the stretch of B.
    /// Called directly (outside automix) or via finalize_pending (automix #121,
    /// beat-matched plan known).
    pub(super) fn promote_pending(
        &mut self,
        mut p: PendingNext,
        ready: PendingReady,
        xf_ms: u64,
        tempo: f64,
    ) {
        let heard_to_its_end = self.pending_eot
            && self
                .mixer
                .as_ref()
                .is_some_and(|m| m.drained.load(Ordering::SeqCst));
        if xf_ms == 0 || !(self.worker.is_none() || heard_to_its_end) {
            self.queue_next(p, ready, xf_ms, tempo);
            return;
        }
        // nothing left to fade: B starts now, alone, if it still follows
        match self.peek_following() {
            Some((index, uri)) if uri == p.uri => p.index = index,
            _ => {
                p.worker.stop();
                return;
            }
        }
        let (cons, spec) = (ready.cons, ready.spec);
        self.become_current(p, spec, ready.meta, ready.duration, tempo, None);
        if let Some(m) = &self.mixer {
            m.send(MixerCmd::SetSource {
                cons,
                channels: spec.channels as usize,
                rate: spec.rate,
            });
        }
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

    pub(super) fn stop_faded(&mut self) {
        if let Some(w) = self.fading.take() {
            w.leave();
        }
    }

    /// The track opened ahead becomes the current one. `heard_from` = frame of
    /// the track that ends where this one starts, when the counters went on from
    /// one to the other; `None` restarts them.
    pub(super) fn become_current(
        &mut self,
        p: PendingNext,
        spec: OutputSpec,
        meta: Box<TrackMeta>,
        duration: Option<f64>,
        tempo: f64,
        heard_from: Option<u64>,
    ) {
        self.preload_dropped_uri = None;
        // they were about the other track
        self.pending_eot = false;
        self.pending_skip = None;
        self.error_streak.clear();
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
        self.tempo = tempo;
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
            // as long as it is heard: the position counts the stretched sound
            st.duration_secs = duration.unwrap_or(0.0) * tempo;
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
