//! Watches the chosen DAC: once switched off, it must be used again when it
//! comes back, instead of staying on the fallback output.

use std::time::{Duration, Instant};

const POLL_EVERY: Duration = Duration::from_secs(2);

/// Polls in a row that must see the DAC again before reopening it: the card is
/// listed slightly before udev gives access to its device node.
const POLLS_BEFORE_BACK: u8 = 2;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum DeviceChange {
    Lost,
    Back,
}

#[derive(Default)]
pub(crate) struct DeviceWatch {
    last_poll: Option<Instant>,
    away: bool,
    seen_again: u8,
}

impl DeviceWatch {
    /// True when the device list is worth reading again (every 2 s).
    pub(crate) fn due(&mut self, now: Instant) -> bool {
        if self
            .last_poll
            .is_some_and(|t| now.duration_since(t) < POLL_EVERY)
        {
            return false;
        }
        self.last_poll = Some(now);
        true
    }

    /// Records whether the DAC is listed; returns each transition once.
    pub(crate) fn observe(&mut self, present: bool) -> Option<DeviceChange> {
        if !present {
            self.seen_again = 0;
            return (!std::mem::replace(&mut self.away, true)).then_some(DeviceChange::Lost);
        }
        if !self.away {
            return None;
        }
        self.seen_again += 1;
        if self.seen_again < POLLS_BEFORE_BACK {
            return None;
        }
        *self = Self {
            last_poll: self.last_poll,
            ..Self::default()
        };
        Some(DeviceChange::Back)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dac_that_stays_plugged_reports_nothing() {
        let mut w = DeviceWatch::default();
        assert!((0..5).all(|_| w.observe(true).is_none()));
    }

    #[test]
    fn a_dac_absent_at_startup_is_lost_once_then_back_once() {
        let mut w = DeviceWatch::default();
        assert_eq!(w.observe(false), Some(DeviceChange::Lost));
        assert_eq!(w.observe(false), None);
        assert_eq!(w.observe(true), None, "udev may not be done yet");
        assert_eq!(w.observe(true), Some(DeviceChange::Back));
        assert_eq!(w.observe(true), None);
        assert_eq!(w.observe(false), Some(DeviceChange::Lost), "second cycle");
    }

    #[test]
    fn a_dac_that_flickers_is_not_reopened() {
        let mut w = DeviceWatch::default();
        w.observe(false);
        assert_eq!(w.observe(true), None);
        assert_eq!(w.observe(false), None);
        assert_eq!(w.observe(true), None, "the count restarts");
        assert_eq!(w.observe(true), Some(DeviceChange::Back));
    }

    #[test]
    fn the_device_list_is_read_every_two_seconds() {
        let mut w = DeviceWatch::default();
        let t0 = Instant::now();
        assert!(w.due(t0));
        assert!(!w.due(t0 + Duration::from_millis(1_999)));
        assert!(w.due(t0 + Duration::from_secs(2)));
        assert!(!w.due(t0 + Duration::from_secs(3)));
    }
}
