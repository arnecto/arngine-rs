//! Performance measurement: times by phase. A module says which phases it measures
//! (`Phases`) and records them in a `Profile`. Everything has a fixed size once created, so
//! recording never allocates. Times are only measured around the work; they are never an
//! input to the simulation.

use std::fmt::Write as _;
use std::marker::PhantomData;
use std::time::Duration;

/// Buckets of a histogram: from `MIN_MS`, each `GROWTH` times wider than the one before,
/// which reaches past 10 s.
const BUCKETS: usize = 832;
const MIN_MS: f64 = 0.001;
/// A percentile is at most this factor above the true value.
const GROWTH: f64 = 1.02;

/// Count, sum, maximum and distribution of a series of times.
#[derive(Clone, Debug)]
pub struct Histogram {
    count: u64,
    sum_ms: f64,
    max_ms: f64,
    buckets: Box<[u32]>,
}

/// What `Histogram::summary` returns, in milliseconds. `p99` is nearest-rank, to within
/// the width of a bucket (2 %).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Summary {
    pub count: u64,
    pub average: f64,
    pub p99: f64,
    pub max: f64,
}

impl Default for Histogram {
    fn default() -> Self {
        Self {
            count: 0,
            sum_ms: 0.0,
            max_ms: 0.0,
            buckets: vec![0; BUCKETS].into_boxed_slice(),
        }
    }
}

impl Histogram {
    pub fn record(&mut self, time: Duration) {
        let ms = time.as_secs_f64() * 1000.0;
        self.count += 1;
        self.sum_ms += ms;
        self.max_ms = self.max_ms.max(ms);
        // A time below `MIN_MS` gives a negative logarithm, which `as` turns into 0.
        let bucket = ((ms / MIN_MS).ln() / GROWTH.ln()) as usize;
        let slot = &mut self.buckets[bucket.min(BUCKETS - 1)];
        *slot = slot.saturating_add(1);
    }

    fn add(&mut self, other: &Self) {
        self.count += other.count;
        self.sum_ms += other.sum_ms;
        self.max_ms = self.max_ms.max(other.max_ms);
        for (slot, &more) in self.buckets.iter_mut().zip(&other.buckets) {
            *slot = slot.saturating_add(more);
        }
    }

    /// `None` if nothing was recorded.
    pub fn summary(&self) -> Option<Summary> {
        if self.count == 0 {
            return None;
        }
        let rank = (self.count * 99).div_ceil(100);
        let mut seen = 0;
        let bucket = self.buckets.iter().position(|&n| {
            seen += u64::from(n);
            seen >= rank
        });
        // The upper edge of the bucket, never above what was really seen.
        let p99 = bucket.map_or(self.max_ms, |b| MIN_MS * GROWTH.powi(b as i32 + 1));
        Some(Summary {
            count: self.count,
            average: self.sum_ms / self.count as f64,
            p99: p99.min(self.max_ms),
            max: self.max_ms,
        })
    }
}

/// What a module times: an enum of its phases.
pub trait Phases: Copy + 'static {
    /// Every phase once, in the order of the report.
    const ALL: &'static [Self];

    /// Its place in `ALL`.
    fn index(self) -> usize;

    /// What the report calls it.
    fn name(self) -> &'static str;
}

/// One histogram per phase.
#[derive(Clone, Debug)]
pub struct Profile<P> {
    phases: Box<[Histogram]>,
    of: PhantomData<P>,
}

impl<P: Phases> Default for Profile<P> {
    fn default() -> Self {
        Self {
            phases: P::ALL.iter().map(|_| Histogram::default()).collect(),
            of: PhantomData,
        }
    }
}

impl<P: Phases> Profile<P> {
    pub fn record(&mut self, phase: P, time: Duration) {
        self.phases[phase.index()].record(time);
    }

    /// Records `time` only if the phase ran at all.
    pub fn record_nonzero(&mut self, phase: P, time: Duration) {
        if !time.is_zero() {
            self.record(phase, time);
        }
    }

    pub fn add(&mut self, other: &Self) {
        for (mine, theirs) in self.phases.iter_mut().zip(&other.phases) {
            mine.add(theirs);
        }
    }

    pub fn summary(&self, phase: P) -> Option<Summary> {
        self.phases[phase.index()].summary()
    }

    /// The table of `--profile`: one line per phase that was recorded.
    pub fn report(&self) -> String {
        let mut out = format!(
            "profile, CPU ms: {:<37}{:>8}{:>10}{:>10}{:>10}",
            "phase", "count", "average", "p99", "max"
        );
        for &phase in P::ALL {
            if let Some(s) = self.summary(phase) {
                // Writing to a `String` cannot fail.
                let _ = write!(
                    out,
                    "\n  {:<52}{:>8}{:>10.3}{:>10.3}{:>10.3}",
                    phase.name(),
                    s.count,
                    s.average,
                    s.p99,
                    s.max
                );
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    #[derive(Clone, Copy)]
    enum Work {
        Whole,
        Part,
    }

    impl Phases for Work {
        const ALL: &'static [Self] = &[Self::Whole, Self::Part];

        fn index(self) -> usize {
            self as usize
        }

        fn name(self) -> &'static str {
            ["work: total", "work:   part"][self.index()]
        }
    }

    #[test]
    fn a_histogram_keeps_count_average_maximum_and_p99() {
        let mut histogram = Histogram::default();
        assert_eq!(histogram.summary(), None);
        for value in 1..=200 {
            histogram.record(ms(value));
        }
        let summary = histogram.summary().expect("recorded");
        assert_eq!(summary.count, 200);
        assert!((summary.average - 100.5).abs() < 1e-9);
        assert_eq!(summary.max, 200.0);
        // Nearest rank 198, within one bucket above.
        assert!(
            summary.p99 >= 198.0 && summary.p99 <= 198.0 * GROWTH,
            "{}",
            summary.p99
        );
    }

    #[test]
    fn times_outside_the_buckets_are_still_counted() {
        let mut histogram = Histogram::default();
        histogram.record(Duration::ZERO);
        assert_eq!(histogram.summary().map(|s| s.p99), Some(0.0));
        histogram.record(Duration::from_secs(100));
        let summary = histogram.summary().expect("recorded");
        assert_eq!((summary.count, summary.max), (2, 100_000.0));
        assert!(summary.p99 <= summary.max);
    }

    #[test]
    fn profiles_add_up_and_report_only_what_ran() {
        let mut first = Profile::<Work>::default();
        first.record(Work::Whole, ms(2));
        first.record_nonzero(Work::Part, Duration::ZERO);
        let mut second = Profile::<Work>::default();
        second.record(Work::Whole, ms(4));
        first.add(&second);
        let step = first.summary(Work::Whole).expect("recorded");
        assert_eq!((step.count, step.average, step.max), (2, 3.0, 4.0));
        assert_eq!(first.summary(Work::Part), None);
        let report = first.report();
        assert!(report.contains("work: total"), "{report}");
        assert!(!report.contains("part"), "{report}");
    }
}
