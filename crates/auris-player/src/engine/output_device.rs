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

    /// Label of the remote (non-DAC) output: `cast:<name>` when casting
    /// (#28), the browser label otherwise.
    pub(super) fn remote_output_label(&self) -> String {
        let st = lock::read(&self.state);
        if st.output_mode == OutputMode::Cast {
            st.audio_device
                .clone()
                .filter(|d| d.starts_with("cast:"))
                .unwrap_or_else(|| "Cast".to_string())
        } else {
            "Navigateur (Jouer ici)".to_string()
        }
    }

    /// Shows the device the engine is on, unless a Cast asked for since is
    /// already shown (#1113).
    pub(super) fn show_device(&self, st: &mut PlayerState, device: Option<String>) {
        if st.output_mode != OutputMode::Cast || self.outputs_asked.load(Ordering::SeqCst) == 0 {
            st.audio_device = device;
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
            self.show_device(&mut st, self.device_name.clone());
            // Choosing a DAC = play on it locally, even if
            // the "Play here" mode was active. An output asked for since is
            // already in the state, and its command follows (#1113).
            if self.outputs_asked.load(Ordering::SeqCst) == 0 {
                st.output_mode = OutputMode::Local;
            }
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

    /// A DAC switched off leaves the USB bus, and playback falls back to the
    /// default output: says so, then goes back to the DAC once it is listed.
    pub(super) fn watch_home_device(&mut self) {
        if self.out_mode.load(Ordering::SeqCst) == 1 || self.dsp_external.load(Ordering::SeqCst) {
            return;
        }
        let Some(home) = self.home_device.clone().filter(|d| !d.is_empty()) else {
            return;
        };
        if self.device_watch.due(std::time::Instant::now()) {
            match self.device_watch.observe(AudioOutput::is_listed(&home)) {
                Some(DeviceChange::Lost) => {
                    tracing::warn!("DAC « {home} » absent (éteint ou débranché)");
                    self.home_is_back = false;
                    // a card still held open comes back under another id (#815)
                    if self
                        .output
                        .as_ref()
                        .is_some_and(|o| o.is_kept_open() && o.name() == home)
                    {
                        self.output = None;
                    }
                    self.publish_msg(
                        "warning",
                        &format!("« {home} » n'est plus détecté (éteint ou débranché) — il sera repris dès son retour"),
                    );
                }
                Some(DeviceChange::Back) => {
                    tracing::info!("DAC « {home} » de nouveau présent");
                    self.home_is_back = true;
                }
                None => {}
            }
        }
        let status = lock::read(&self.state).status;
        // reopening restarts the track: wait for the user to resume it
        if !self.home_is_back || status == PlayStatus::Paused {
            return;
        }
        self.home_is_back = false;
        match AudioOutput::new(Some(&home)) {
            Ok(out) => {
                self.adopt_output(out, Some(home.clone()));
                self.publish_msg("info", &format!("« {home} » est de nouveau disponible"));
                self.publish();
            }
            Err(e) => self.publish_msg("error", &format!("peripherique audio: {e}")),
        }
    }
}
