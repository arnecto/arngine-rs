//! The rules that need no world: which zone counts next, and what a best time is.

/// What entering a zone of the course means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entered {
    /// The next checkpoint.
    Passed,
    /// The finish, with all checkpoints passed.
    Finished,
    /// A later checkpoint or the finish, with checkpoints left out before it.
    TooSoon,
    /// A checkpoint that was passed already.
    Nothing,
}

/// The checkpoints of a course, passed in order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Order {
    checkpoints: usize,
    passed: usize,
}

impl Order {
    pub fn new(checkpoints: usize) -> Self {
        Self {
            checkpoints,
            passed: 0,
        }
    }

    /// Checkpoints passed and checkpoints of the course.
    pub fn progress(&self) -> (usize, usize) {
        (self.passed, self.checkpoints)
    }

    /// The car has come to checkpoint `index`, from 0; `checkpoints` is the finish.
    pub fn enter(&mut self, index: usize) -> Entered {
        if index > self.passed {
            Entered::TooSoon
        } else if index < self.passed {
            Entered::Nothing
        } else if index == self.checkpoints {
            Entered::Finished
        } else {
            self.passed += 1;
            Entered::Passed
        }
    }
}

/// Whether `time` beats the best time there is, if there is one.
pub fn is_record(best: Option<f32>, time: f32) -> bool {
    best.is_none_or(|best| time < best)
}

/// A saved value as a best time: what is no time is none.
pub fn best_time(saved: Option<f64>) -> Option<f32> {
    saved
        .map(|time| time as f32)
        .filter(|time| time.is_finite() && *time > 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checkpoints_count_in_order_only() {
        let mut order = Order::new(2);
        assert_eq!(order.enter(2), Entered::TooSoon);
        assert_eq!(order.enter(1), Entered::TooSoon);
        assert_eq!(order.enter(0), Entered::Passed);
        assert_eq!(order.enter(0), Entered::Nothing);
        assert_eq!(order.enter(2), Entered::TooSoon);
        assert_eq!(order.enter(1), Entered::Passed);
        assert_eq!(order.progress(), (2, 2));
        assert_eq!(order.enter(2), Entered::Finished);
    }

    #[test]
    fn only_a_shorter_time_is_a_record_and_nonsense_is_no_time() {
        assert!(is_record(None, 40.0));
        assert!(is_record(Some(40.0), 39.0));
        assert!(!is_record(Some(40.0), 40.0));
        assert!(!is_record(Some(40.0), 41.0));
        assert_eq!(best_time(Some(12.5)), Some(12.5));
        for wrong in [None, Some(0.0), Some(-3.0), Some(1e300)] {
            assert_eq!(best_time(wrong), None, "{wrong:?}");
        }
    }
}
