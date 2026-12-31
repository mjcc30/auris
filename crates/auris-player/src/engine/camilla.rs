//! CamillaDSP bridge of the engine (#82): delegating the output to it, and
//! falling back to the internal DSP.

use std::sync::atomic::Ordering;

use auris_core::{CamillaSettings, CamillaStatus};

use super::{Engine, lock};
use crate::camilla::{self, OutputChoice};
use crate::eq::EqBandParams;
use crate::output::AudioOutput;

impl Engine {
    /// Applies the CamillaDSP bridge settings (#82): probes the instance over
    /// websocket, activates the requested profile, then delegates the output (loopback /
    /// pipe) or falls back to the internal DSP with a warning.
    pub(super) fn apply_camilla(&mut self, c: CamillaSettings) {
        let was_delegated = self.dsp_external.load(Ordering::SeqCst);
        let mut status = if c.enabled && c.mode != auris_core::CamillaMode::Websocket {
            camilla::probe_blocking(c.ws_url.trim())
        } else if c.enabled {
            // websocket mode: still probe for the status / profile
            camilla::probe_blocking(c.ws_url.trim())
        } else {
            CamillaStatus::default()
        };
        // Select the requested profile when the instance is reachable.
        if c.enabled
            && status.reachable
            && let Some(p) = c
                .profile
                .as_deref()
                .map(str::trim)
                .filter(|p| !p.is_empty())
        {
            match camilla::select_profile_blocking(c.ws_url.trim(), p) {
                Ok(()) => {
                    self.publish_msg("info", &format!("CamillaDSP: profil « {p} » activé"));
                    status.active_profile = Some(p.to_string());
                }
                Err(e) => self.publish_msg(
                    "warning",
                    &format!("CamillaDSP: profil « {p} » non appliqué: {e}"),
                ),
            }
        }
        let reachable = status.reachable;
        let choice = camilla::resolve_output(&c, reachable);
        let mut delegated = false;
        let mut note: Option<String> = None;
        match &choice {
            OutputChoice::Delegate { target } => {
                if !was_delegated {
                    self.home_device = self.device_name.clone();
                }
                let out = if c.mode == auris_core::CamillaMode::Pipe {
                    Ok(AudioOutput::pipe(target))
                } else {
                    AudioOutput::new(Some(target))
                };
                match out {
                    Ok(o) => {
                        delegated = true;
                        self.dsp_external.store(true, Ordering::SeqCst);
                        self.adopt_output(o, Some(target.clone()));
                        note = Some(format!("CamillaDSP: sortie déléguée vers « {target} »"));
                    }
                    Err(e) => {
                        note = Some(format!(
                            "CamillaDSP: périphérique de capture « {target} » indisponible ({e}) — repli DSP interne"
                        ));
                        self.fallback_internal(&mut status);
                    }
                }
            }
            OutputChoice::Internal => {
                if c.enabled && !reachable && c.mode != auris_core::CamillaMode::Websocket {
                    let why = status
                        .error
                        .clone()
                        .unwrap_or_else(|| "instance injoignable".into());
                    if c.fallback_internal {
                        note = Some(format!(
                            "CamillaDSP injoignable ({why}) — repli sur le DSP interne"
                        ));
                    } else {
                        note = Some(format!(
                            "CamillaDSP injoignable ({why}) et repli interne désactivé — lecture sur la sortie courante sans DSP externe"
                        ));
                    }
                }
                if was_delegated {
                    // back to the internal DSP: we return to the "home" device
                    self.dsp_external.store(false, Ordering::SeqCst);
                    match AudioOutput::new(self.home_device.as_deref()) {
                        Ok(o) => self.adopt_output(o, self.home_device.clone()),
                        Err(e) => self.publish_msg(
                            "warning",
                            &format!("retour sortie « {:?} » impossible: {e}", self.home_device),
                        ),
                    }
                }
            }
        }
        if let Some(n) = &note {
            let kind = if n.contains("indisponible") || n.contains("injoignable") {
                "warning"
            } else {
                "info"
            };
            self.publish_msg(kind, n);
        }
        // reapply the internal EQ if we leave the delegation
        if was_delegated && !delegated {
            let dsp_ext = self.dsp_external.load(Ordering::SeqCst);
            lock::write(&self.karaoke).enabled = self.playback.karaoke && !dsp_ext;
            let bands = self
                .playback
                .eq
                .bands
                .iter()
                .map(|b| EqBandParams {
                    freq_hz: b.freq_hz,
                    gain_db: b.gain_db,
                })
                .collect();
            lock::write(&self.eq).set_params(self.playback.eq.enabled, bands);
        }
        self.camilla = c;
        status.reachable = reachable;
        *lock::write(&self.camilla_status) = status;
    }

    /// Fallback to the internal DSP: local DSP reactivated, "home" output.
    fn fallback_internal(&mut self, status: &mut CamillaStatus) {
        self.dsp_external.store(false, Ordering::SeqCst);
        lock::write(&self.karaoke).enabled = self.playback.karaoke;
        if let Ok(o) = AudioOutput::new(self.home_device.as_deref()) {
            self.adopt_output(o, self.home_device.clone());
        }
        lock::write(&self.eq).set_enabled(self.playback.eq.enabled);
        status
            .error
            .get_or_insert_with(|| "repli DSP interne".into());
    }
}
