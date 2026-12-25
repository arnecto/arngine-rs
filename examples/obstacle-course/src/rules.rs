//! The rules that need no world: which zone counts next, what a time is and which are the
//! best ones.

use std::fmt::Write as _;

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

/// How many times are kept for a level.
pub const TIMES: usize = 5;

/// The best times of a level, the shortest first.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Times {
    times: [f32; TIMES],
    count: usize,
}

impl Times {
    pub fn as_slice(&self) -> &[f32] {
        &self.times[..self.count]
    }

    pub fn best(&self) -> Option<f32> {
        self.as_slice().first().copied()
    }

    /// Puts a time in its place, behind those that are equal to it. Returns the place, from
    /// 0 for a new best time; `None` if it is not among the best or is no time.
    pub fn add(&mut self, time: f32) -> Option<usize> {
        if !is_time(time) {
            return None;
        }
        let place = self.as_slice().partition_point(|&kept| kept <= time);
        if place == TIMES {
            return None;
        }
        self.count = (self.count + 1).min(TIMES);
        self.times.copy_within(place..TIMES - 1, place + 1);
        self.times[place] = time;
        Some(place)
    }

    /// The times as they are saved: seconds with spaces between them.
    pub fn to_saved(&self) -> String {
        let mut text = String::new();
        for (place, time) in self.as_slice().iter().enumerate() {
            let gap = if place == 0 { "" } else { " " };
            let _ = write!(text, "{gap}{time}");
        }
        text
    }

    /// Reads what `to_saved` wrote. What is no time is left out.
    pub fn from_saved(text: &str) -> Self {
        let mut times = Self::default();
        for time in text.split_whitespace().filter_map(|word| word.parse().ok()) {
            times.add(time);
        }
        times
    }
}

fn is_time(time: f32) -> bool {
    time.is_finite() && time > 0.0
}

/// A saved value as a best time: what is no time is none.
pub fn best_time(saved: Option<f64>) -> Option<f32> {
    saved.map(|time| time as f32).filter(|&time| is_time(time))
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
    fn nonsense_is_no_time() {
        assert_eq!(best_time(Some(12.5)), Some(12.5));
        for wrong in [None, Some(0.0), Some(-3.0), Some(1e300), Some(f64::NAN)] {
            assert_eq!(best_time(wrong), None, "{wrong:?}");
        }
    }

    #[test]
    fn the_table_keeps_the_five_shortest_times_in_order() {
        let mut times = Times::default();
        assert_eq!(times.best(), None);
        assert_eq!(times.add(30.0), Some(0));
        assert_eq!(times.add(40.0), Some(1));
        assert_eq!(times.add(20.0), Some(0));
        // An equal time is behind the one that was there.
        assert_eq!(times.add(20.0), Some(1));
        assert_eq!(times.add(35.0), Some(3));
        assert_eq!(times.as_slice(), [20.0, 20.0, 30.0, 35.0, 40.0]);
        assert_eq!(times.add(40.0), None);
        assert_eq!(times.add(50.0), None);
        assert_eq!(times.add(25.0), Some(2));
        assert_eq!(times.as_slice(), [20.0, 20.0, 25.0, 30.0, 35.0]);
        for wrong in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            assert_eq!(times.add(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn a_saved_table_is_read_again_and_nonsense_in_it_is_left_out() {
        let mut times = Times::default();
        for time in [26.1, 25.983334, 31.5] {
            times.add(time);
        }
        assert_eq!(Times::from_saved(&times.to_saved()), times);
        assert_eq!(Times::from_saved("").as_slice(), [0.0_f32; 0]);
        assert_eq!(
            Times::from_saved("9 x -1 NaN inf 8 7 6 5 4").as_slice(),
            [4.0, 5.0, 6.0, 7.0, 8.0]
        );
    }
}
