//! Burn rate of a window, from two samples of the same window.

use crate::model::{Percent, Window};
use time::OffsetDateTime;

/// How fast a window is being used, measured between two samples.
#[derive(Debug, Clone, Copy, PartialEq)]
#[must_use]
pub struct Pace {
    burn_per_hour: f64,
    remaining: Percent,
    measured_at: OffsetDateTime,
}

impl Pace {
    /// Pace from an earlier and a later sample of one window. Returns None when
    /// either sample has no remaining figure, the samples are not in order, or
    /// they share a timestamp.
    pub fn between(
        earlier: (&Window, OffsetDateTime),
        later: (&Window, OffsetDateTime),
    ) -> Option<Pace> {
        let (earlier_window, earlier_at) = earlier;
        let (later_window, later_at) = later;
        let before = earlier_window.remaining?.get() as f64;
        let after = later_window.remaining?.get();
        let hours = (later_at - earlier_at).as_seconds_f64() / 3600.0;
        if hours <= 0.0 {
            return None;
        }
        Some(Pace {
            burn_per_hour: (before - after as f64) / hours,
            remaining: Percent::clamped(after as i64),
            measured_at: later_at,
        })
    }

    /// Percentage points used per hour. Negative when the window was reset in between.
    pub fn burn_per_hour(&self) -> f64 {
        self.burn_per_hour
    }

    /// Remaining percent at the later sample.
    pub fn remaining(&self) -> Percent {
        self.remaining
    }

    /// When the later sample was taken.
    pub fn measured_at(&self) -> OffsetDateTime {
        self.measured_at
    }

    /// When the window would run out at the current burn rate, counted from `now`.
    /// None when the window is not being used.
    pub fn projected_exhaustion(&self, now: OffsetDateTime) -> Option<OffsetDateTime> {
        if self.burn_per_hour <= 0.0 {
            return None;
        }
        let elapsed_hours = (now - self.measured_at).as_seconds_f64().max(0.0) / 3600.0;
        let left_now = (self.remaining.get() as f64 - self.burn_per_hour * elapsed_hours).max(0.0);
        let hours_left = left_now / self.burn_per_hour;
        Some(now + time::Duration::seconds_f64(hours_left * 3600.0))
    }

    /// Whether the window lasts until its reset at the current burn rate. None
    /// when the window has no reset time or is not being used.
    pub fn will_last_until_reset(&self, window: &Window, now: OffsetDateTime) -> Option<bool> {
        let reset = window.resets_at?;
        let exhaustion = self.projected_exhaustion(now)?;
        Some(exhaustion >= reset)
    }
}
