use serde::{Deserialize, Serialize};

/// A difference larger than this is a seek, applied at once.
const JUMP_MS: f64 = 1000.0;
/// Smaller differences are spread over this long.
const EASE_MS: f64 = 500.0;

/// Where playback is. Times are Unix milliseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Clock {
    pub elapsed_ms: f64,
    pub measured_ms: f64,
    /// 0 while paused.
    pub rate: f64,
    /// What is still to be eased away, counted from `ease_from_ms`.
    pub ease_ms: f64,
    pub ease_from_ms: f64,
}

impl Clock {
    pub fn new(elapsed_ms: f64, measured_ms: f64, rate: f64) -> Self {
        Self { elapsed_ms, measured_ms, rate, ease_ms: 0.0, ease_from_ms: 0.0 }
    }

    fn raw(&self, now_ms: f64) -> f64 {
        self.elapsed_ms + (now_ms - self.measured_ms).max(0.0) * self.rate
    }

    fn precise(&self, now_ms: f64) -> f64 {
        let left = 1.0 - ((now_ms - self.ease_from_ms) / EASE_MS).clamp(0.0, 1.0);
        (self.raw(now_ms) + self.ease_ms * left).max(0.0)
    }

    pub fn position(&self, now_ms: f64) -> i64 {
        self.precise(now_ms) as i64
    }

    /// Takes a new report from the player. While playing, a small correction is eased in so
    /// highlighting doesn't twitch.
    pub fn update(self, elapsed_ms: f64, measured_ms: f64, rate: f64, now_ms: f64) -> Self {
        let mut next = Self::new(elapsed_ms, measured_ms, rate);
        let gap = self.precise(now_ms) - next.raw(now_ms);
        // Easing runs the clock at `rate - gap / EASE_MS`, which must not go below zero.
        if rate > 0.0 && self.rate > 0.0 && gap.abs() <= JUMP_MS.min(EASE_MS * rate) {
            next.ease_ms = gap;
            next.ease_from_ms = now_ms;
        }
        next
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn advances_with_the_rate() {
        assert_eq!(Clock::new(1000.0, 50_000.0, 1.0).position(52_000.0), 3000);
        assert_eq!(Clock::new(1000.0, 50_000.0, 2.0).position(52_000.0), 5000);
    }

    #[test]
    fn paused_stays_put_however_old_the_report() {
        assert_eq!(Clock::new(42_000.0, 0.0, 0.0).position(9e12), 42_000);
    }

    #[test]
    fn small_corrections_ease_and_never_run_backwards() {
        for off in [-300.0, 300.0, 499.0] {
            let c = Clock::new(0.0, 0.0, 1.0).update(10_000.0 - off, 10_000.0, 1.0, 10_000.0);
            assert_eq!(c.position(10_000.0), 10_000, "no jump at the moment of the report");
            let mut last = 0;
            for t in 0..=600 {
                let p = c.position(10_000.0 + t as f64);
                assert!(p >= last, "went back at {t} for {off}");
                last = p;
            }
            assert_eq!(c.position(10_500.0), (10_500.0 - off) as i64);
        }
    }

    #[test]
    fn a_seek_applies_at_once() {
        let c = Clock::new(0.0, 0.0, 1.0);
        assert_eq!(c.update(60_000.0, 5000.0, 1.0, 5000.0).position(5000.0), 60_000);
        assert_eq!(c.update(0.0, 5000.0, 1.0, 5000.0).position(5000.0), 0);
    }

    #[test]
    fn pausing_lands_on_the_reported_spot() {
        assert_eq!(Clock::new(0.0, 0.0, 1.0).update(4900.0, 5000.0, 0.0, 5000.0).position(8000.0), 4900);
    }

    #[test]
    fn never_negative() {
        assert_eq!(Clock::new(-500.0, 0.0, 0.0).position(0.0), 0);
    }
}
