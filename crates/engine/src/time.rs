//! The fixed timestep and the accumulator that turns frame time into steps.

/// Fixed simulation timestep: 1/60 s.
pub const DT: f32 = 1.0 / 60.0;
/// At most this many steps run per rendered frame; excess accumulated time is dropped.
pub(crate) const MAX_STEPS_PER_FRAME: u32 = 5;

/// Fixed-step accumulator: turns elapsed frame time into a number of steps.
#[derive(Default)]
pub(crate) struct Accumulator {
    accumulated: f32,
}

impl Accumulator {
    /// Adds `frame_seconds` and returns how many fixed steps to run now (at most
    /// `MAX_STEPS_PER_FRAME`). Time beyond that cap is dropped.
    pub(crate) fn advance(&mut self, frame_seconds: f32) -> u32 {
        self.accumulated += frame_seconds.max(0.0);
        let mut steps = 0;
        while self.accumulated >= DT && steps < MAX_STEPS_PER_FRAME {
            self.accumulated -= DT;
            steps += 1;
        }
        if steps == MAX_STEPS_PER_FRAME && self.accumulated >= DT {
            self.accumulated = 0.0;
        }
        steps
    }

    /// Forgets the time that is due, because a step could not run now. No steps are made up
    /// for after a stall, however long it was.
    pub(crate) fn drop_time(&mut self) {
        self.accumulated = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accumulator_caps_and_drops() {
        let mut acc = Accumulator::default();
        assert_eq!(acc.advance(DT * 0.5), 0);
        assert_eq!(acc.advance(DT * 0.6), 1);
        assert_eq!(acc.advance(1.0), MAX_STEPS_PER_FRAME);
        // Excess was dropped, so a tiny frame runs no steps.
        assert_eq!(acc.advance(0.0), 0);
    }

    #[test]
    fn no_time_builds_up_while_steps_cannot_run() {
        let mut acc = Accumulator::default();
        for _ in 0..600 {
            assert!(acc.advance(DT * 1.01) <= 2);
            acc.drop_time();
        }
        assert_eq!(acc.advance(DT * 0.5), 0);
        assert_eq!(acc.advance(DT * 0.6), 1);
    }
}
