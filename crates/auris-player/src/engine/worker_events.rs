//! What the engine does for each [`WorkerMsg`] of the current track.

use std::sync::atomic::Ordering;

use auris_core::{BrowserFrame, PlayStatus, public_link};

use super::{Engine, RING_CHUNKS, WorkerMsg, lock};
use crate::mixer::{MixerCmd, spawn_mixer};
use crate::output::AudioOutput;

impl Engine {
    pub(super) fn handle_worker_msg(&mut self, msg: WorkerMsg) {
        match msg {
            WorkerMsg::Ready {
                spec,
                meta,
                duration,
                cons,
            } => {
                let uri = self.pending_uri.clone().unwrap_or_default();
                // decode started fine: forget previous open/decode failures (#550)
                self.error_streak.clear();
                self.opened = true;
                // If the track comes from the queue (play_queue / playTrack), we
                // keep its real Track (library id) instead of
                // resynthesizing one with a random id — otherwise "Share" on the
                // current track returns "track not found".
                let queued = {
                    let st = lock::read(&self.state);
                    st.queue_index
                        .and_then(|i| st.queue.get(i))
                        .filter(|t| t.uri == uri)
                        .cloned()
                };
                let mut track = queued
                    .unwrap_or_else(|| crate::track_meta::track_from_uri(&uri, &meta, duration));
                if track.duration_secs.is_none() {
                    track.duration_secs = duration.or(meta.duration_secs);
                }
                if meta.format.is_some() {
                    track.format = meta.format;
                }
                if self.output.is_none() {
                    if self.out_mode.load(Ordering::SeqCst) == 1 {
                        // "Play here": the browser IS the output (DAC muted).
                        // We don't open a local device — otherwise an
                        // enumerated but unusable device (headless CI, WSL without a
                        // sound card) would make the stream and playback fail.
                        self.output = Some(AudioOutput::browser_only(&self.remote_output_label()));
                    } else {
                        match AudioOutput::new(self.device_name.as_deref()) {
                            Ok(mut o) => {
                                o.set_exclusive(self.exclusive.load(Ordering::SeqCst));
                                self.device_name = Some(o.name().to_string());
                                self.output = Some(o);
                            }
                            Err(e) => {
                                {
                                    // chosen DAC unavailable at startup (unplugged):
                                    // we fall back to the OS default output with a
                                    // published warning, rather than staying silent.
                                    match AudioOutput::new(None) {
                                        Ok(mut o) => {
                                            o.set_exclusive(self.exclusive.load(Ordering::SeqCst));
                                            self.publish_msg(
                                                "warning",
                                                &format!(
                                                "sortie audio: {e} — bascule sur « {} » (defaut)",
                                                o.name()
                                            ),
                                            );
                                            self.device_name = Some(o.name().to_string());
                                            self.output = Some(o);
                                        }
                                        Err(e2) => {
                                            self.publish_msg(
                                                "error",
                                                &format!("sortie audio: {e} / defaut: {e2}"),
                                            );
                                            return;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                // Bridge worker -> mixer -> callback: the mixer handles the crossfade
                // to the next track in the same output ring.
                let (mixer, cons_out) = spawn_mixer(
                    self.generation.clone(),
                    RING_CHUNKS,
                    self.frames_out.clone(),
                );
                mixer.send(MixerCmd::SetSource {
                    cons,
                    channels: spec.channels as usize,
                    rate: spec.rate,
                });
                self.mixer = Some(mixer);
                let build_res = {
                    let out = self.output.as_mut().unwrap();
                    out.set_dsd_native(self.playback.dsd_mode == auris_core::DsdMode::Native);
                    out.build_stream(
                        &spec,
                        cons_out,
                        self.volume.clone(),
                        self.muted.clone(),
                        self.frames_out.clone(),
                        self.generation.clone(),
                        self.max_volume.clone(),
                        self.curve.clone(),
                        self.vol_mode.clone(),
                        self.out_mode.clone(),
                        self.browser_tx.clone(),
                        self.eq.clone(),
                        self.karaoke.clone(),
                    )
                };
                if let Some(n) = self.output.as_mut().and_then(AudioOutput::take_notice) {
                    self.publish_msg("warning", &n);
                }
                if let Err(e) = build_res {
                    // A stream that won't open must not leave the UI on a
                    // phantom "playing" at position 0: we go back to Stopped and
                    // we publish the error. For a .dsf, we add the DoP hint if
                    // the WASAPI mix format is incompatible with the carrier.
                    let mut msg = format!("flux audio: {e}");
                    if spec.is_dsd_dop {
                        let mix = crate::wasapi_dop::device_mix_format(self.device_name.as_deref());
                        if let Some(hint) = crate::wasapi_dop::dop_mismatch_hint(mix, spec.rate) {
                            msg.push_str(&format!(" — {hint}"));
                        }
                        // DoP refused too (DSD512 is past every DoP carrier): same
                        // track, same DAC, converted to PCM (#756)
                        if !self.dsd_pcm_fallback {
                            self.dsd_pcm_fallback = true;
                            self.publish_msg("warning", &format!("{msg} — repli DSD vers PCM"));
                            let seek = self.seek_after_ready;
                            self.start_track(uri, seek);
                            return;
                        }
                    }
                    // If a specific device was selected and refuses the stream
                    // (e.g. "Not allowed" in Windows sound settings, or DAC
                    // unplugged), we relaunch the track on the OS default output
                    // with a warning, rather than staying silent.
                    let cur_name = self
                        .output
                        .as_ref()
                        .map(|o| o.name().to_string())
                        .unwrap_or_default();
                    let local_device = self.out_mode.load(Ordering::SeqCst) == 0
                        && self
                            .output
                            .as_ref()
                            .map(|o| o.has_device())
                            .unwrap_or(false);
                    if local_device
                        && !cur_name.is_empty()
                        && let Ok(mut o) = AudioOutput::new(None)
                    {
                        o.set_exclusive(self.exclusive.load(Ordering::SeqCst));
                        let def = o.name().to_string();
                        if def != cur_name {
                            self.publish_msg(
                                "warning",
                                &format!(
                                    "{msg} — bascule sur « {def} » (sortie par défaut de l'OS)"
                                ),
                            );
                            self.device_name = Some(def);
                            self.output = Some(o);
                            let seek = self.seek_after_ready;
                            self.start_track(uri, seek);
                            return;
                        }
                    }
                    self.publish_msg("error", &msg);
                    {
                        let mut st = lock::write(&self.state);
                        st.status = PlayStatus::Stopped;
                        st.position_secs = 0.0;
                    }
                    self.publish();
                    return;
                }
                self.dsd_pcm_fallback = false;
                let out = self.output.as_ref().unwrap();
                self.cur_spec = Some(spec);
                self.cur_rate.store(spec.rate as u64, Ordering::SeqCst);
                *lock::write(&self.browser_spec) = Some((spec.rate, u16::from(spec.channels)));
                let _ = self.browser_tx.send(BrowserFrame::Spec {
                    rate: spec.rate,
                    channels: u16::from(spec.channels),
                });
                {
                    let mut st = lock::write(&self.state);
                    st.current = Some(track);
                    st.duration_secs = duration.unwrap_or(0.0);
                    // unknown duration = live stream (webradio): infinite playback
                    st.is_live = duration.is_none() && meta.duration_secs.is_none();
                    st.stream_title = None;
                    st.position_secs = 0.0;
                    st.status = PlayStatus::Playing;
                    // stream without tags (line-in #75, raw stream): the
                    // decoder spec is authoritative for the format actually played
                    st.current_format = meta
                        .format
                        .or_else(|| Some(crate::spec_format::spec_format(spec)));
                    // Without a local device ("Play here" only), we keep the
                    // chosen device name rather than "Browser".
                    let device = if out.has_device() {
                        Some(out.name().to_string())
                    } else {
                        self.device_name.clone()
                    };
                    self.show_device(&mut st, device);
                    st.output_backend = out.backend().to_string();
                }
                // what was decoded so far is the start of the track: purged. A live
                // stream has no fixed position
                let live = lock::read(&self.state).is_live;
                let from = self.seek_after_ready.take();
                if let Some(s) = from.filter(|s| *s > 0.0 && !live) {
                    self.jump(s, false);
                }
                self.publish();
            }
            WorkerMsg::Seeked(_) => {
                // the counters moved when the jump was asked for
                self.seeks_pending = self.seeks_pending.saturating_sub(1);
                self.publish();
            }
            WorkerMsg::EndOfTrack if self.seeks_pending > 0 => {} // before the jump
            WorkerMsg::Bpm(bpm) => {
                if let Some(b) = bpm {
                    let uri = self.pending_uri.clone().unwrap_or_default();
                    tracing::debug!("engine: BPM {b:.1} pour {}", public_link(&uri));
                    lock::lock(&self.bpm).insert(uri, b);
                }
            }
            WorkerMsg::EndOfTrack => {
                tracing::debug!(
                    "engine: EndOfTrack recu, frames_out={} pos={:.2} — attente drain anneau de sortie",
                    self.frames_out.load(Ordering::SeqCst),
                    lock::read(&self.state).position_secs
                );
                // The worker signals EOF when ITS ring is empty, but the
                // mixer may have buffered the rest in the output ring:
                // we wait for it to be actually consumed (drained)
                // before transitioning, otherwise we would cut the end of the track.
                self.pending_eot = true;
            }
            // the next track follows by itself in the mixer
            WorkerMsg::Error(e) if self.next_is_queued() => self.publish_msg("error", &e),
            WorkerMsg::Error(e) => self.on_track_error(&e, std::time::Instant::now()),
        }
    }
}
