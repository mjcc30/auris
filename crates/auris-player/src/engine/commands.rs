//! What the engine does for each [`Command`] it receives.

use std::sync::atomic::Ordering;

use auris_core::{OutputMode, PlayStatus, VolumeCurve, VolumeMode};

use super::{Command, Engine, lock};
use crate::decoder::TrackMeta;
use crate::device_watch::DeviceWatch;
use crate::eq::EqBandParams;
use crate::output::AudioOutput;

impl Engine {
    pub(super) fn handle_command(&mut self, cmd: Command) {
        match cmd {
            Command::PlayUri(uri) => {
                let t = crate::track_meta::track_from_uri(&uri, &TrackMeta::default(), None);
                {
                    let mut st = lock::write(&self.state);
                    st.queue = vec![t.clone()].into();
                    st.queue_index = Some(0);
                    // #770: same as play_queue_index — show the requested
                    // track now, not the previous one frozen until Ready.
                    st.current = Some(t.clone());
                    st.position_secs = 0.0;
                    st.duration_secs = t.duration_secs.unwrap_or(0.0);
                    // a single-track queue: fresh shuffle cycle (#838).
                    // Lock ordering: state → shuffle_order (#838 iter 3).
                    *lock::write(&self.shuffle_order) = None;
                }
                self.start_track(uri, None);
                self.set_status(PlayStatus::Playing);
                self.publish();
            }
            Command::PlayQueue(tracks, idx) => {
                {
                    let mut st = lock::write(&self.state);
                    st.queue = tracks.into();
                    st.queue_index = Some(idx.min(st.queue.len().saturating_sub(1)));
                    // a new queue: fresh shuffle cycle (#838).
                    // Lock ordering: state → shuffle_order (#838 iter 3).
                    *lock::write(&self.shuffle_order) = None;
                }
                self.play_queue_index(idx);
            }
            Command::PlayQueueIndex(idx) => {
                self.play_queue_index(idx);
            }
            Command::Enqueued => {
                // the state is already updated synchronously by
                // PlayerEngine::insert; we only publish the WebSocket event.
                self.publish_queue();
            }
            Command::Pause => self.pause(),
            Command::Resume => self.resume(),
            Command::QueueRestored => {
                self.publish_queue();
                self.publish();
            }
            Command::Settled(done) => {
                let _ = done.send(());
            }
            Command::Stop => self.stop_playback(),
            Command::Next => {
                if let Some(i) = self.next_index() {
                    self.play_queue_index(i);
                } else {
                    self.stop_playback();
                }
            }
            Command::Prev => {
                if let Some(i) = self.prev_index() {
                    self.play_queue_index(i);
                }
            }
            Command::Seek(secs) => self.seek(secs),
            Command::SetVolume(v) => {
                let max = self.max_volume.load(Ordering::SeqCst).max(1);
                let v = v.min(max);
                self.volume.store(v, Ordering::SeqCst);
                lock::write(&self.state).volume = v;
                self.publish();
            }
            Command::ApplyPlayback(p) => {
                self.playback = p.as_ref().clone();
                self.max_volume.store(p.max_volume.max(1), Ordering::SeqCst);
                self.curve.store(
                    if p.volume_curve == VolumeCurve::Linear {
                        1
                    } else {
                        0
                    },
                    Ordering::SeqCst,
                );
                self.vol_mode.store(
                    if p.volume_mode == VolumeMode::Disabled {
                        1
                    } else {
                        0
                    },
                    Ordering::SeqCst,
                );
                let mut st = lock::write(&self.state);
                st.max_volume = p.max_volume;
                st.volume_mode = match p.volume_mode {
                    VolumeMode::Disabled => "disabled".into(),
                    VolumeMode::Software => "software".into(),
                };
                // re-clamps the current volume to the new max
                let v = st.volume.min(p.max_volume.max(1));
                st.volume = v;
                drop(st);
                self.volume.store(v, Ordering::SeqCst);
                self.crossfade_ms.store(
                    (p.crossfade_secs.clamp(0.0, 12.0) * 1000.0) as u64,
                    Ordering::SeqCst,
                );
                self.automix_on.store(p.automix, Ordering::SeqCst);
                self.automix_max_ms
                    .store((p.automix_max_secs.min(12) as u64) * 1000, Ordering::SeqCst);
                self.gapless.store(p.gapless, Ordering::SeqCst);
                // Parametric EQ: hot update (version bump -> chain rebuilt).
                // Short-circuited if the DSP is delegated to CamillaDSP (#82).
                let dsp_ext = self.dsp_external.load(Ordering::SeqCst);
                {
                    let mut k = lock::write(&self.karaoke);
                    k.enabled = p.karaoke && !dsp_ext;
                    k.intensity = p.karaoke_intensity;
                }
                let bands =
                    p.eq.bands
                        .iter()
                        .map(|b| EqBandParams {
                            freq_hz: b.freq_hz,
                            gain_db: b.gain_db,
                        })
                        .collect();
                lock::write(&self.eq).set_params(p.eq.enabled && !dsp_ext, bands);
                self.publish();
            }
            Command::ApplyCamilla(c) => {
                self.apply_camilla(*c);
                self.publish();
            }
            Command::SetMuted(m) => {
                self.muted.store(m, Ordering::SeqCst);
                lock::write(&self.state).muted = m;
                self.publish();
            }
            Command::SetRepeat(repeat, stop_after) => {
                {
                    let mut st = lock::write(&self.state);
                    st.repeat = repeat;
                    st.stop_after = stop_after;
                }
                self.publish();
            }
            Command::SetShuffle(s) => {
                {
                    let mut st = lock::write(&self.state);
                    st.shuffle = s;
                    if !s {
                        // leaving shuffle: the cycle order is dropped (#838).
                        // Lock ordering: state → shuffle_order (#838 iter 3).
                        *lock::write(&self.shuffle_order) = None;
                    }
                }
                self.publish();
            }
            Command::ClearQueue => self.clear_queue(),
            Command::ReplaceUpcoming(tracks) => self.replace_upcoming(tracks),
            Command::RemoveQueueItems(range) => self.remove_queue_items(range),
            Command::ReorderQueue(how) => self.reorder_queue(how),
            Command::SelectDevice(name) => {
                match AudioOutput::new(name.as_deref()) {
                    Ok(out) => {
                        // manual choice of a DAC: we leave the
                        // CamillaDSP delegation (#82) and we remember this DAC as "home"
                        self.dsp_external.store(false, Ordering::SeqCst);
                        self.home_device = name.clone();
                        self.device_watch = DeviceWatch::default();
                        self.home_is_back = false;
                        self.adopt_output(out, name);
                    }
                    Err(e) => self.publish_msg("error", &format!("peripherique audio: {e}")),
                }
                self.publish();
            }
            Command::SetOutputMode(m) => {
                self.out_mode.store(
                    if matches!(m, OutputMode::Browser | OutputMode::Cast) {
                        1
                    } else {
                        0
                    },
                    Ordering::SeqCst,
                );
                lock::write(&self.state).output_mode = m;
                // #656: a browser-only output has no DAC; going back to Local
                // must reopen one, or the PCM keeps going to the browser.
                if m == OutputMode::Local
                    && !self.dsp_external.load(Ordering::SeqCst)
                    && self.output.as_ref().is_some_and(|o| !o.has_device())
                {
                    let home = self
                        .home_device
                        .clone()
                        .or_else(|| self.device_name.clone())
                        .filter(|d| !d.starts_with("cast:"));
                    match AudioOutput::new(home.as_deref()) {
                        Ok(out) => self.adopt_output(out, home),
                        Err(e) => self.publish_msg("error", &format!("peripherique audio: {e}")),
                    }
                }
                self.publish();
            }
            Command::SetCastOutput(name) => {
                // Hot switch to a Chromecast (#28): the DAC is muted and the
                // PCM goes to /cast/stream (same path as "Play here"), the
                // current track is replayed at its position like a DAC change.
                self.out_mode.store(1, Ordering::SeqCst);
                let label = name
                    .as_deref()
                    .map(|n| format!("cast:{n}"))
                    .or_else(|| self.device_name.clone().filter(|d| d.starts_with("cast:")));
                let pos = lock::read(&self.state).position_secs;
                let uri = lock::read(&self.state)
                    .current
                    .as_ref()
                    .map(|t| t.uri.clone());
                {
                    let mut st = lock::write(&self.state);
                    st.output_mode = OutputMode::Cast;
                    st.audio_device = label.clone();
                }
                self.device_name = label;
                let out = AudioOutput::browser_only(&self.remote_output_label());
                if let Some(uri) = uri {
                    if lock::read(&self.state).status != PlayStatus::Stopped {
                        self.output = Some(out);
                        self.start_track(uri, Some(pos));
                    } else {
                        self.output = Some(out);
                    }
                } else {
                    self.output = Some(out);
                }
                self.publish();
            }
            Command::SetExclusive(on) => {
                self.exclusive.store(on, Ordering::SeqCst);
                if let Some(out) = &mut self.output {
                    out.set_exclusive(on);
                }
                self.publish();
            }
        }
    }
}
