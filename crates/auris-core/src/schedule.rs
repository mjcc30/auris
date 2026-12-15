//! Sleep timer and wake-up alarm (equivalent of Volumio's "Sleep" settings).
//!
//! Pure logic, testable without a real clock: everything goes through `now`
//! (unix timestamp) and `offset_secs` (local time offset vs UTC, e.g. 3600 in
//! winter in Paris).
//!
//! - Sleep: one-shot. When `sleep_timer` is N minutes, a deadline is armed at
//!   `now + N*60`; when it expires, the `Alarm::Sleep` event is emitted once.
//!   Re-arming the same value triggers nothing again (you must change the value
//!   or disable it and then re-enable it).
//! - Wake: `wake_time` "HH:MM" in local time; each time the target time is
//!   reached (once per day), `Alarm::Wake` is emitted.

use serde::{Deserialize, Serialize};

use crate::settings::parse_hhmm;

/// Alarm event triggered by [`tick`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Alarm {
    /// The sleep timer has expired: pause playback.
    Sleep,
    /// The wake-up time has been reached: resume playback.
    Wake,
}

/// Internal state persisted between two [`tick`] calls.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlarmState {
    /// The `sleep_timer` value the deadline was armed for.
    sleep_setting: Option<u32>,
    /// Sleep deadline (unix timestamp), if armed.
    sleep_deadline: Option<i64>,
    /// Sleep already fired for this setting (one-shot).
    sleep_fired: bool,
    /// Day (local day number) of the last wake-up trigger.
    last_wake_day: Option<i64>,
}

impl AlarmState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Current sleep-timer deadline (if armed and not yet consumed).
    pub fn sleep_deadline(&self) -> Option<i64> {
        if self.sleep_fired {
            None
        } else {
            self.sleep_deadline
        }
    }
}

/// Seconds elapsed since midnight in local time.
pub fn local_secs_of_day(now: i64, offset_secs: i32) -> u32 {
    let local = now + i64::from(offset_secs);
    (local.rem_euclid(86_400)) as u32
}

/// Day number in local time (for the daily one-shot wake-up).
pub fn local_day(now: i64, offset_secs: i32) -> i64 {
    (now + i64::from(offset_secs)).div_euclid(86_400)
}

/// Computes the alarms to trigger at instant `now`.
///
/// - `sleep_minutes`: current `playback.sleep_timer` setting (None = off).
/// - `wake`: current `playback.wake_time` setting ("HH:MM" or None).
/// - `st`: state updated in place.
///
/// Returns the list of triggered events (0, 1 or 2 items).
pub fn tick(
    now: i64,
    offset_secs: i32,
    sleep_minutes: Option<u32>,
    wake: Option<&str>,
    st: &mut AlarmState,
) -> Vec<Alarm> {
    let mut events = Vec::new();

    // --- sleep timer (one-shot) ---
    if st.sleep_setting != sleep_minutes {
        st.sleep_setting = sleep_minutes;
        st.sleep_deadline = sleep_minutes.map(|m| now + i64::from(m) * 60);
        st.sleep_fired = false;
    }
    if let Some(deadline) = st.sleep_deadline
        && !st.sleep_fired
        && now >= deadline
    {
        st.sleep_fired = true;
        events.push(Alarm::Sleep);
    }

    // --- daily wake-up at HH:MM local time ---
    if let Some(target) = wake.and_then(parse_hhmm) {
        let secs = u32::from(target.0) * 3600 + u32::from(target.1) * 60;
        let today = local_day(now, offset_secs);
        // unix timestamp of today's occurrence (local time)
        let occurrence = today * 86_400 - i64::from(offset_secs) + i64::from(secs);
        if now >= occurrence && now < occurrence + 60 && st.last_wake_day != Some(today) {
            st.last_wake_day = Some(today);
            events.push(Alarm::Wake);
        }
    }

    events
}

#[cfg(test)]
mod tests {
    use super::*;

    // 2026-01-15 12:00:00 UTC = 1768478400
    const NOON: i64 = 1_768_478_400;

    #[test]
    fn local_secs_of_day_et_jour() {
        // UTC
        assert_eq!(local_secs_of_day(NOON, 0), 12 * 3600);
        assert_eq!(local_day(NOON, 0), NOON / 86_400);
        // Paris winter (UTC+1): 13:00 local
        assert_eq!(local_secs_of_day(NOON, 3600), 13 * 3600);
        // after UTC midnight but still the previous day in negative local time (UTC-5)
        let minuit_utc = NOON - 12 * 3600 + 60; // 00:01 UTC
        assert_eq!(local_secs_of_day(minuit_utc, -5 * 3600), 19 * 3600 + 60);
        assert_eq!(local_day(minuit_utc, -5 * 3600), local_day(NOON, 0) - 1);
    }

    #[test]
    fn sleep_se_declenche_une_fois() {
        let mut st = AlarmState::new();
        // armed at t0 for 30 min
        let ev = tick(NOON, 0, Some(30), None, &mut st);
        assert!(ev.is_empty());
        assert_eq!(st.sleep_deadline(), Some(NOON + 30 * 60));
        // before the deadline: nothing
        assert!(tick(NOON + 29 * 60, 0, Some(30), None, &mut st).is_empty());
        // at the deadline: Sleep
        let ev = tick(NOON + 30 * 60, 0, Some(30), None, &mut st);
        assert_eq!(ev, vec![Alarm::Sleep]);
        // one-shot: nothing afterwards, even much later
        assert!(tick(NOON + 3600, 0, Some(30), None, &mut st).is_empty());
        assert_eq!(st.sleep_deadline(), None);
        // changing the value re-arms it
        let ev = tick(NOON + 3600, 0, Some(15), None, &mut st);
        assert!(ev.is_empty());
        assert_eq!(st.sleep_deadline(), Some(NOON + 3600 + 15 * 60));
        // disabling cuts everything off
        assert!(tick(NOON + 7200, 0, None, None, &mut st).is_empty());
        assert_eq!(st.sleep_deadline(), None);
    }

    #[test]
    fn sleep_rearm_apres_desactivation() {
        let mut st = AlarmState::new();
        tick(NOON, 0, Some(30), None, &mut st);
        tick(NOON + 30 * 60, 0, Some(30), None, &mut st); // fired
        tick(NOON + 31 * 60, 0, None, None, &mut st); // off
        tick(NOON + 32 * 60, 0, Some(30), None, &mut st); // re-armed
        assert_eq!(st.sleep_deadline(), Some(NOON + 32 * 60 + 30 * 60));
    }

    #[test]
    fn wake_se_declenche_une_fois_par_jour() {
        let mut st = AlarmState::new();
        // A 07:00 alarm configured at 23:00 must wait for tomorrow.
        let day_start = (NOON / 86_400) * 86_400;
        let at_23h = day_start + 23 * 3600;
        assert!(tick(at_23h, 0, None, Some("07:00"), &mut st).is_empty());
        // Restarting at 09:00 must not replay today's alarm.
        let mut restarted = AlarmState::new();
        assert!(tick(day_start + 9 * 3600, 0, None, Some("07:00"), &mut restarted).is_empty());
        // One minute window includes its first second, but excludes its end.
        assert!(
            tick(
                day_start + 24 * 3600 + 7 * 3600 - 1,
                0,
                None,
                Some("07:00"),
                &mut st
            )
            .is_empty()
        );
        let next_day_7h = day_start + 24 * 3600 + 7 * 3600;
        assert_eq!(
            tick(next_day_7h, 0, None, Some("07:00"), &mut st),
            vec![Alarm::Wake]
        );
        assert!(tick(next_day_7h + 59, 0, None, Some("07:00"), &mut st).is_empty());
        assert!(tick(next_day_7h + 60, 0, None, Some("07:00"), &mut st).is_empty());
        // the next day at 07:00: trigger
        let following_day_7h = next_day_7h + 24 * 3600;
        assert!(tick(following_day_7h - 1, 0, None, Some("07:00"), &mut st).is_empty());
        assert_eq!(
            tick(following_day_7h, 0, None, Some("07:00"), &mut st),
            vec![Alarm::Wake]
        );
    }

    #[test]
    fn wake_avant_l_heure_ne_declenche_pas() {
        let mut st = AlarmState::new();
        // 06:00 UTC, wake at 07:00 -> nothing
        let t = (NOON / 86_400) * 86_400 + 6 * 3600;
        assert!(tick(t, 0, None, Some("07:00"), &mut st).is_empty());
        // at exactly 07:00: trigger
        let ev = tick(t + 3600, 0, None, Some("07:00"), &mut st);
        assert_eq!(ev, vec![Alarm::Wake]);
    }

    #[test]
    fn wake_heure_locale_avec_offset() {
        let mut st = AlarmState::new();
        // 06:00 UTC = 07:00 in Paris (UTC+1) -> exact local wake time
        let t = (NOON / 86_400) * 86_400 + 6 * 3600;
        let ev = tick(t, 3600, None, Some("07:00"), &mut st);
        assert_eq!(ev, vec![Alarm::Wake]);
        // at 05:59 UTC = 06:59 local -> not yet
        let mut st2 = AlarmState::new();
        let ev2 = tick(t - 60, 3600, None, Some("07:00"), &mut st2);
        assert!(ev2.is_empty());
    }

    #[test]
    fn wake_invalide_ignore() {
        let mut st = AlarmState::new();
        assert!(tick(NOON, 0, None, Some("99:99"), &mut st).is_empty());
        assert!(tick(NOON, 0, None, None, &mut st).is_empty());
    }

    #[test]
    fn sleep_et_wake_peuvent_coincider() {
        let mut st = AlarmState::new();
        let t = (NOON / 86_400) * 86_400 + 12 * 3600; // 12:00 UTC
        let ev = tick(t, 0, Some(1), Some("12:00"), &mut st);
        // sleep armed for +1 min (not yet expired), wake at 12:00 -> Wake only
        assert_eq!(ev, vec![Alarm::Wake]);
        let ev = tick(t + 60, 0, Some(1), Some("12:00"), &mut st);
        assert_eq!(ev, vec![Alarm::Sleep]);
    }
}
