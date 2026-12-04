//! Pace engine: turns per-second input counts into a stable Focus/Power level.
//! Pure logic: no I/O, no threads, no knowledge of which keys were pressed.

/// Rolling-average window length in seconds.
pub const WINDOW_SECS: usize = 60;
/// Seconds a candidate level must hold before the stable level changes.
pub const HOLD_SECS: u32 = 100;

/// Per-second score weights and caps (max total = 100).
pub const KEY_CAP: u32 = 10; // keys per second counted
pub const KEY_WEIGHT: f64 = 5.0; // max 50
pub const CLICK_CAP: u32 = 4; // clicks per second counted
pub const CLICK_WEIGHT: f64 = 5.0; // max 20
pub const MOUSE_CAP_PX: f64 = 1500.0; // pixels per second counted
pub const MOUSE_WEIGHT: f64 = 0.02; // max 30

pub const SWITCH_CAP: u32 = 2; // window switches per second counted
/// A switch is rare and deliberate: one per 8 s reaches Power (avg 31.25).
/// Not part of the 100-point per-second maximum above.
pub const SWITCH_WEIGHT: f64 = 250.0;

/// Burst fast path: window switches counted over this many seconds.
pub const BURST_WINDOW_SECS: usize = 30;
/// Switches in the burst window needed at switch sensitivity 1.0.
pub const BURST_SWITCHES: f64 = 6.0;
/// Seconds a burst must stay active before Power is entered directly.
pub const BURST_HOLD_SECS: u32 = 15;

/// Average-score thresholds at sensitivity 1.0 (divided by sensitivity).
pub const POWER_THRESHOLD: f64 = 30.0;
/// Hysteresis margin: to drop out of Power the average must fall this far
/// below the threshold (also divided by sensitivity).
pub const HYSTERESIS_MARGIN: f64 = 3.0;

const MIN_SENSITIVITY: f64 = 0.1;
const MAX_SENSITIVITY: f64 = 10.0;

fn sanitize_sensitivity(s: f64) -> f64 {
    if s.is_finite() {
        s.clamp(MIN_SENSITIVITY, MAX_SENSITIVITY)
    } else {
        1.0
    }
}

fn sanitize_switch_sensitivity(s: f64) -> f64 {
    if s.is_finite() {
        s.clamp(0.5, 3.0)
    } else {
        1.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Focus,
    Power,
}

pub struct PaceEngine {
    sensitivity: f64,
    switch_sensitivity: f64,
    ring: [f64; WINDOW_SECS],
    next: usize,
    /// Raw (uncapped) window switches per second over the last BURST_WINDOW_SECS.
    switch_ring: [u32; BURST_WINDOW_SECS],
    switch_next: usize,
    burst_active: bool,
    burst_secs: u32,
    stable: Level,
    candidate: Level,
    pending_secs: u32,
    score: f64,
}

impl PaceEngine {
    pub fn new(sensitivity: f64) -> Self {
        Self {
            sensitivity: sanitize_sensitivity(sensitivity),
            switch_sensitivity: 1.0,
            ring: [0.0; WINDOW_SECS],
            next: 0,
            switch_ring: [0; BURST_WINDOW_SECS],
            switch_next: 0,
            burst_active: false,
            burst_secs: 0,
            stable: Level::Focus,
            candidate: Level::Focus,
            pending_secs: 0,
            score: 0.0,
        }
    }

    pub fn set_sensitivity(&mut self, s: f64) {
        self.sensitivity = sanitize_sensitivity(s);
    }

    pub fn set_switch_sensitivity(&mut self, s: f64) {
        self.switch_sensitivity = sanitize_switch_sensitivity(s);
    }

    /// Drops back to Focus: clears the window, pending hold and burst state. Settings are kept.
    pub fn reset(&mut self) {
        self.ring = [0.0; WINDOW_SECS];
        self.next = 0;
        self.switch_ring = [0; BURST_WINDOW_SECS];
        self.switch_next = 0;
        self.burst_active = false;
        self.burst_secs = 0;
        self.stable = Level::Focus;
        self.candidate = Level::Focus;
        self.pending_secs = 0;
        self.score = 0.0;
    }

    /// Current stable level.
    pub fn level(&self) -> Level {
        self.stable
    }

    /// Current rolling-average activity score (0..=100).
    pub fn score(&self) -> f64 {
        self.score
    }

    /// Seconds left until a pending level change takes effect, or None when no change is pending.
    pub fn hold_left(&self) -> Option<u32> {
        (self.candidate != self.stable).then(|| HOLD_SECS.saturating_sub(self.pending_secs))
    }

    /// Average score at which the level next changes (ignoring the hold).
    pub fn next_threshold(&self) -> f64 {
        match self.stable {
            Level::Focus => POWER_THRESHOLD / self.sensitivity,
            Level::Power => (POWER_THRESHOLD - HYSTERESIS_MARGIN) / self.sensitivity,
        }
    }

    /// Call once per second with that second's counts; returns the stable level.
    pub fn tick(&mut self, keys: u32, clicks: u32, mouse_px: f64, switches: u32) -> Level {
        let mouse_px = if mouse_px.is_finite() { mouse_px } else { 0.0 };
        let sec = keys.min(KEY_CAP) as f64 * KEY_WEIGHT
            + clicks.min(CLICK_CAP) as f64 * CLICK_WEIGHT
            + mouse_px.clamp(0.0, MOUSE_CAP_PX) * MOUSE_WEIGHT
            + switches.min(SWITCH_CAP) as f64 * SWITCH_WEIGHT;
        self.ring[self.next] = sec;
        self.next = (self.next + 1) % WINDOW_SECS;
        self.score = self.ring.iter().sum::<f64>() / WINDOW_SECS as f64;

        self.switch_ring[self.switch_next] = switches;
        self.switch_next = (self.switch_next + 1) % BURST_WINDOW_SECS;
        let needed = ((BURST_SWITCHES / self.switch_sensitivity).ceil() as u64).max(1);
        let recent: u64 = self.switch_ring.iter().map(|&n| n as u64).sum();
        self.burst_active = recent >= needed;

        self.candidate = self.candidate_level();
        if self.burst_active {
            self.burst_secs += 1;
            if self.burst_secs >= BURST_HOLD_SECS && self.stable == Level::Focus {
                self.stable = Level::Power;
                self.pending_secs = 0;
                self.candidate = Level::Power;
            }
        } else {
            self.burst_secs = 0;
        }
        if self.candidate == self.stable {
            self.pending_secs = 0;
        } else {
            self.pending_secs += 1;
            if self.pending_secs >= HOLD_SECS {
                self.stable = self.candidate;
                self.pending_secs = 0;
            }
        }
        self.stable
    }

    fn candidate_level(&self) -> Level {
        if self.burst_active {
            return Level::Power;
        }
        let power = POWER_THRESHOLD / self.sensitivity;
        let margin = HYSTERESIS_MARGIN / self.sensitivity;
        if self.score >= power || (self.candidate == Level::Power && self.score >= power - margin) {
            Level::Power
        } else {
            Level::Focus
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // keys=20 (capped 10), clicks=8 (capped 4), mouse huge (capped) => 100 points.
    fn max_tick(e: &mut PaceEngine) -> Level {
        e.tick(20, 8, 9999.0, 0)
    }

    #[test]
    fn burst_crosses_threshold_but_hold_blocks_it() {
        let mut e = PaceEngine::new(1.0);
        for _ in 0..200 {
            assert_eq!(e.tick(0, 0, 0.0, 0), Level::Focus);
        }
        let mut crossed = false;
        for _ in 0..60 {
            assert_eq!(max_tick(&mut e), Level::Focus);
            crossed |= e.score() >= POWER_THRESHOLD;
        }
        assert!(crossed, "burst must push the average past the Power threshold");
        for _ in 0..400 {
            assert_eq!(e.tick(0, 0, 0.0, 0), Level::Focus);
        }
    }

    #[test]
    fn sustained_activity_changes_exactly_after_hold() {
        let mut e = PaceEngine::new(1.0);
        let mut first_cross = None;
        for t in 1..=300u32 {
            let lvl = max_tick(&mut e);
            if first_cross.is_none() && e.score() >= POWER_THRESHOLD {
                first_cross = Some(t);
            }
            match first_cross {
                Some(c) if t >= c + HOLD_SECS - 1 => {
                    assert_eq!(lvl, Level::Power, "tick {t}");
                    assert_eq!(t, c + HOLD_SECS - 1, "changed later than expected");
                    return;
                }
                _ => assert_eq!(lvl, Level::Focus, "changed early at tick {t}"),
            }
        }
        panic!("level never changed");
    }

    #[test]
    fn dropping_back_to_focus_works() {
        let mut e = PaceEngine::new(1.0);
        for _ in 0..300 {
            max_tick(&mut e);
        }
        assert_eq!(e.level(), Level::Power);
        for _ in 0..(WINDOW_SECS as u32 + HOLD_SECS) {
            e.tick(0, 0, 0.0, 0);
        }
        assert_eq!(e.level(), Level::Focus);
    }

    #[test]
    fn hovering_inside_hysteresis_band_does_not_flap() {
        let mut e = PaceEngine::new(1.0);
        for _ in 0..300 {
            e.tick(10, 0, 0.0, 0); // 50 pts/s -> Power
        }
        assert_eq!(e.level(), Level::Power);
        let (mut below, mut above) = (false, false);
        for cycle in 0..4 {
            // 28.5 pts/s: below the raw threshold (30) but inside the band (>= 27).
            // 32 pts/s: above it. Each below stretch (150 s) outlasts HOLD_SECS.
            for (keys, mouse) in [(5, 175.0), (6, 100.0)] {
                for _ in 0..150 {
                    assert_eq!(e.tick(keys, 0, mouse, 0), Level::Power);
                    if cycle > 0 {
                        below |= e.score() < POWER_THRESHOLD;
                        above |= e.score() > POWER_THRESHOLD;
                        assert!(e.score() >= POWER_THRESHOLD - HYSTERESIS_MARGIN);
                    }
                }
            }
        }
        assert!(below && above, "score must cross the raw threshold both ways");
    }

    #[test]
    fn below_the_band_leaves_power() {
        let mut e = PaceEngine::new(1.0);
        for _ in 0..300 {
            e.tick(10, 0, 0.0, 0);
        }
        // 25 pts/s is under 27: Power must be dropped after the hold.
        for _ in 0..(WINDOW_SECS as u32 + HOLD_SECS) {
            e.tick(5, 0, 0.0, 0);
        }
        assert_eq!(e.level(), Level::Focus);
    }

    #[test]
    fn higher_sensitivity_reaches_power() {
        let run = |s: f64| {
            let mut e = PaceEngine::new(s);
            let mut lvl = Level::Focus;
            for _ in 0..600 {
                lvl = e.tick(4, 0, 0.0, 0); // 20 pts/s
            }
            lvl
        };
        assert_eq!(run(1.0), Level::Focus);
        assert_eq!(run(2.0), Level::Power);
        // Lower sensitivity raises the bar: 40 pts/s no longer suffices at 0.5 (needs 60).
        let mut e = PaceEngine::new(0.5);
        for _ in 0..600 {
            e.tick(8, 0, 0.0, 0);
        }
        assert_eq!(e.level(), Level::Focus);
    }

    #[test]
    fn non_finite_sensitivity_and_mouse_are_harmless() {
        for bad in [f64::INFINITY, f64::NAN] {
            let mut e = PaceEngine::new(bad);
            for _ in 0..200 {
                assert_eq!(e.tick(0, 0, 0.0, 0), Level::Focus);
            }
            let mut e = PaceEngine::new(1.0);
            e.set_sensitivity(bad);
            for _ in 0..200 {
                assert_eq!(e.tick(0, 0, 0.0, 0), Level::Focus);
            }
        }
        let mut e = PaceEngine::new(1.0);
        e.set_sensitivity(1e9);
        for _ in 0..200 {
            assert_eq!(e.tick(0, 0, 0.0, 0), Level::Focus);
        }
        let mut e = PaceEngine::new(1.0);
        for _ in 0..200 {
            e.tick(0, 0, f64::NAN, 0);
            assert!(e.score().is_finite());
        }
        assert_eq!(e.score(), 0.0);
    }

    // Each switch also counts as 2 key presses (modifier + Tab).
    fn switching(period: u32, secs: u32) -> (Level, Option<u32>) {
        let mut e = PaceEngine::new(1.0);
        let (mut lvl, mut changed) = (Level::Focus, None);
        for t in 0..secs {
            let sw = (t % period == 0) as u32;
            let new = e.tick(2 * sw, 0, 0.0, sw);
            if new != lvl && changed.is_none() {
                changed = Some(t + 1);
            }
            lvl = new;
        }
        (lvl, changed)
    }

    #[test]
    fn switch_every_8s_reaches_power() {
        let (lvl, at) = switching(8, 400);
        assert_eq!(lvl, Level::Power);
        assert!(at.unwrap() <= 200, "took {at:?}");
    }

    #[test]
    fn switch_every_12s_stays_focus() {
        let (lvl, at) = switching(12, 600);
        assert_eq!(lvl, Level::Focus);
        assert_eq!(at, None);
    }

    #[test]
    fn short_switch_burst_changes_nothing() {
        let mut e = PaceEngine::new(1.0);
        for t in 0..400 {
            let sw = if t >= 100 && t < 103 { 1 } else { 0 };
            assert_eq!(e.tick(2 * sw, 0, 0.0, sw), Level::Focus, "tick {t}");
        }
    }

    #[test]
    fn switches_capped_per_second() {
        let mut a = PaceEngine::new(1.0);
        let mut b = PaceEngine::new(1.0);
        a.tick(0, 0, 0.0, 2);
        b.tick(0, 0, 0.0, 50);
        assert_eq!(a.score(), b.score());
    }

    // Feeds `n` switches in the first 3 s, then idle; returns the tick where Power was first seen.
    fn burst_power_tick(e: &mut PaceEngine, n: u32, ticks: u32) -> Option<u32> {
        for t in 1..=ticks {
            let sw = if t <= 3 { n / 3 + u32::from(t <= n % 3) } else { 0 };
            if e.tick(0, 0, 0.0, sw) == Level::Power {
                return Some(t);
            }
        }
        None
    }

    #[test]
    fn six_switches_reach_power_in_about_15s() {
        let mut e = PaceEngine::new(1.0);
        let t = burst_power_tick(&mut e, 6, 60).expect("burst must reach Power");
        assert!((15..=20).contains(&t), "reached at {t}");
    }

    #[test]
    fn five_switches_do_not_burst() {
        let mut e = PaceEngine::new(1.0);
        assert_eq!(burst_power_tick(&mut e, 5, 400), None);
    }

    #[test]
    fn switch_sensitivity_two_needs_three() {
        let mut e = PaceEngine::new(1.0);
        e.set_switch_sensitivity(2.0);
        assert!(burst_power_tick(&mut e, 3, 60).is_some());
        let mut e = PaceEngine::new(1.0);
        e.set_switch_sensitivity(2.0);
        assert_eq!(burst_power_tick(&mut e, 2, 400), None);
        e.set_switch_sensitivity(f64::NAN);
        assert_eq!(e.switch_sensitivity, 1.0);
        e.set_switch_sensitivity(99.0);
        assert_eq!(e.switch_sensitivity, 3.0);
    }

    #[test]
    fn burst_expires_then_drops_after_normal_hold() {
        let mut e = PaceEngine::new(1.0);
        let t = burst_power_tick(&mut e, 6, 60).unwrap();
        // The burst (ticks 1..=3) leaves the 30 s window at tick 31; Power holds until then.
        for _ in t..30 {
            assert_eq!(e.tick(0, 0, 0.0, 0), Level::Power);
            assert!(e.burst_active);
        }
        // Tick 31: burst over; the normal 100 s hold starts here, so Focus arrives at HOLD_SECS ticks.
        assert_eq!(e.tick(0, 0, 0.0, 0), Level::Power);
        assert!(!e.burst_active);
        assert_eq!(e.burst_secs, 0);
        for i in 0..(HOLD_SECS - 2) {
            assert_eq!(e.tick(0, 0, 0.0, 0), Level::Power, "dropped early at {i}");
        }
        assert_eq!(e.tick(0, 0, 0.0, 0), Level::Focus);
    }

    #[test]
    fn reset_drops_power_to_focus() {
        let mut e = PaceEngine::new(2.0);
        for _ in 0..300 {
            max_tick(&mut e);
        }
        assert_eq!(e.level(), Level::Power);
        e.reset();
        assert_eq!(e.level(), Level::Focus);
        assert_eq!(e.score(), 0.0);
        assert_eq!(e.hold_left(), None);
        assert_eq!(e.sensitivity, 2.0);
        assert_eq!(e.tick(0, 0, 0.0, 0), Level::Focus);
    }

    #[test]
    fn hold_left_none_then_counts_down() {
        let mut e = PaceEngine::new(1.0);
        assert_eq!(e.hold_left(), None);
        e.tick(0, 0, 0.0, 0);
        assert_eq!(e.hold_left(), None);
        let mut prev = None;
        for _ in 0..200 {
            max_tick(&mut e);
            if let Some(left) = e.hold_left() {
                if let Some(p) = prev {
                    assert_eq!(left, p - 1);
                } else {
                    assert_eq!(left, HOLD_SECS - 1);
                }
                prev = Some(left);
            }
        }
        assert!(prev.is_some());
        assert_eq!(e.level(), Level::Power);
        assert_eq!(e.hold_left(), None);
    }

    #[test]
    fn next_threshold_per_level_and_sensitivity() {
        let mut e = PaceEngine::new(1.0);
        assert_eq!(e.next_threshold(), POWER_THRESHOLD);
        let mut e2 = PaceEngine::new(2.0);
        assert_eq!(e2.next_threshold(), POWER_THRESHOLD / 2.0);
        for _ in 0..300 {
            max_tick(&mut e);
            max_tick(&mut e2);
        }
        assert_eq!(e.level(), Level::Power);
        assert_eq!(e.next_threshold(), POWER_THRESHOLD - HYSTERESIS_MARGIN);
        assert_eq!(e2.next_threshold(), (POWER_THRESHOLD - HYSTERESIS_MARGIN) / 2.0);
    }
}
