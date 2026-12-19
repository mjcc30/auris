//! Output device of the engine: switching to another DAC and recovering a
//! lost one.

use super::*;

impl Engine {
    /// If the exclusive WASAPI stream was invalidated (DAC unplugged or taken over,
    /// AUDCLNT_E_DEVICE_INVALIDATED), we rebuild the audio output and
    /// restart the current track at its position. Guard: one attempt max
    /// every 5 s so as not to spam if the device dies in a loop.
    pub(super) fn maybe_recover_exclusive(&mut self) {
        let dead = self
            .output
            .as_ref()
            .map(|o| o.exclusive_dead())
            .unwrap_or(false);
        if !dead {
            return;
        }
        let now = std::time::Instant::now();
        if let Some(t) = self.exclusive_recover_at
            && now.duration_since(t) < Duration::from_secs(5)
        {
            return;
        }
        self.exclusive_recover_at = Some(now);
        let (status, pos, uri) = {
            let st = lock::read(&self.state);
            (
                st.status,
                st.position_secs,
                st.current.as_ref().map(|t| t.uri.clone()),
            )
        };
        tracing::warn!("wasapi exclusif: flux invalidé — reconnexion du périphérique audio");
        self.output = None; // Drop -> Stop + join of the worker (already stopped)
        let want_exclusive = self.exclusive.load(Ordering::SeqCst);
        if self.out_mode.load(Ordering::SeqCst) == 1 {
            // "Play here": the browser is the output (DAC muted).
            self.output = Some(AudioOutput::browser_only(&self.remote_output_label()));
            self.publish_msg(
                "warning",
                "périphérique audio invalidé — lecture basculée sur « Jouer ici » (navigateur)",
            );
        } else {
            // We first retry the chosen device (maybe plugged back in),
            // then the OS default output.
            let mut rebuilt: Option<(AudioOutput, Option<String>)> = None;
            for name in [self.device_name.clone(), None] {
                if let Ok(mut o) = AudioOutput::new(name.as_deref()) {
                    o.set_exclusive(want_exclusive);
                    rebuilt = Some((o, name));
                    break;
                }
            }
            match rebuilt {
                Some((o, name)) => {
                    let def = o.name().to_string();
                    self.publish_msg(
                        "warning",
                        &format!("périphérique audio invalidé — reconnexion sur « {def} »"),
                    );
                    self.device_name = name.or(Some(def));
                    self.output = Some(o);
                }
                None => {
                    self.publish_msg(
                        "error",
                        "périphérique audio invalidé et aucune sortie disponible — lecture arrêtée",
                    );
                    self.stop_playback();
                    return;
                }
            }
        }
        if status == PlayStatus::Playing
            && let Some(uri) = uri
        {
            self.start_track(uri, Some(pos));
        }
    }

    /// Adopts a new audio output: remembers the device, switches to
    /// local mode, and replays the current track at its position (hot DAC
    /// change, like SelectDevice).
    pub(super) fn adopt_output(&mut self, mut out: AudioOutput, requested: Option<String>) {
        out.set_exclusive(self.exclusive.load(Ordering::SeqCst));
        let pos = lock::read(&self.state).position_secs;
        let uri = lock::read(&self.state)
            .current
            .as_ref()
            .map(|t| t.uri.clone());
        self.device_name = requested.or_else(|| Some(out.name().to_string()));
        {
            let mut st = lock::write(&self.state);
            st.audio_device = self.device_name.clone();
            // Choosing a DAC = play on it locally, even if
            // the "Play here" mode was active.
            st.output_mode = OutputMode::Local;
        }
        self.out_mode.store(0, Ordering::SeqCst);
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
    }
}
