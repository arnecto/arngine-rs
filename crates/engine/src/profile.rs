//! Performance measurement for `--frames` and `--profile`: per-phase CPU times, triangle
//! and draw call counts and mesh rebuilds. Everything has a fixed size once created, so
//! recording never allocates. Times are only measured around the work; they are never an
//! input to the simulation.

use std::fmt::Write as _;
use std::time::Duration;

use crate::car::MAX_CARS;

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

/// What is timed, in the order of the report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    ModelLoad,
    SimBuild,
    RendererCreation,
    Step,
    Rapier,
    Crushing,
    Crumple,
    LatticeBend,
    Hulls,
    Acquire,
    Rebuild,
    Normals,
    NormalTurns,
    VertexWrites,
    Uploads,
    Encode,
    Submit,
    Present,
}

impl Phase {
    const ALL: [Phase; 18] = [
        Phase::ModelLoad,
        Phase::SimBuild,
        Phase::RendererCreation,
        Phase::Step,
        Phase::Rapier,
        Phase::Crushing,
        Phase::Crumple,
        Phase::LatticeBend,
        Phase::Hulls,
        Phase::Acquire,
        Phase::Rebuild,
        Phase::Normals,
        Phase::NormalTurns,
        Phase::VertexWrites,
        Phase::Uploads,
        Phase::Encode,
        Phase::Submit,
        Phase::Present,
    ];

    fn name(self) -> &'static str {
        match self {
            Phase::ModelLoad => "load: car model",
            Phase::SimBuild => "load: simulation build",
            Phase::RendererCreation => "load: renderer creation",
            Phase::Step => "step: total",
            Phase::Rapier => "step: rapier",
            Phase::Crushing => "step: crushing (denting steps)",
            Phase::Crumple => "step:   crumple",
            Phase::LatticeBend => "step:   lattice bend",
            Phase::Hulls => "step: collision hulls",
            Phase::Acquire => "frame: surface acquire",
            Phase::Rebuild => "frame: mesh rebuild",
            Phase::Normals => "frame:   normals",
            Phase::NormalTurns => "frame:   normal turns",
            Phase::VertexWrites => "frame:   vertex buffer writes",
            Phase::Uploads => "frame: instance/debris/paint uploads",
            Phase::Encode => "frame: encode",
            Phase::Submit => "frame: submit",
            Phase::Present => "frame: present",
        }
    }
}

/// One histogram per phase.
#[derive(Clone, Debug)]
pub struct Profile {
    phases: [Histogram; Phase::ALL.len()],
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            phases: std::array::from_fn(|_| Histogram::default()),
        }
    }
}

impl Profile {
    pub fn record(&mut self, phase: Phase, time: Duration) {
        self.phases[phase as usize].record(time);
    }

    /// Records `time` only if the phase ran at all.
    pub fn record_nonzero(&mut self, phase: Phase, time: Duration) {
        if !time.is_zero() {
            self.record(phase, time);
        }
    }

    pub fn add(&mut self, other: &Self) {
        for (mine, theirs) in self.phases.iter_mut().zip(&other.phases) {
            mine.add(theirs);
        }
    }

    pub fn summary(&self, phase: Phase) -> Option<Summary> {
        self.phases[phase as usize].summary()
    }

    /// The table of `--profile`: one line per phase that was recorded.
    pub fn report(&self) -> String {
        let mut out = format!(
            "profile, CPU ms: {:<37}{:>8}{:>10}{:>10}{:>10}",
            "phase", "count", "average", "p99", "max"
        );
        for phase in Phase::ALL {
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

/// Draw calls and triangles.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DrawCount {
    pub draws: u64,
    pub triangles: u64,
}

impl DrawCount {
    /// Counts one draw call of `triangles` triangles for each of `instances` instances.
    pub fn draw(&mut self, triangles: u32, instances: u32) {
        self.draws += 1;
        self.triangles += u64::from(triangles) * u64::from(instances);
    }
}

/// What the car renderer measures.
#[derive(Clone, Debug, Default)]
pub struct RenderStats {
    pub profile: Profile,
    frames: u64,
    drawn: DrawCount,
    /// By index of the car in the scene.
    rebuilds: [Histogram; MAX_CARS],
}

impl RenderStats {
    /// Adds what one rendered frame drew.
    pub fn frame(&mut self, drawn: DrawCount) {
        self.frames += 1;
        self.drawn.draws += drawn.draws;
        self.drawn.triangles += drawn.triangles;
    }

    /// Adds one mesh rebuild of the car at `index`. Those of the first frame, which makes
    /// every mesh, are loading rather than damage and are left out.
    pub fn rebuild(&mut self, index: usize, time: Duration) {
        if self.frames > 0
            && let Some(histogram) = self.rebuilds.get_mut(index)
        {
            histogram.record(time);
        }
    }

    /// The lines of `--frames` in the car scene; `names` are the cars' by index.
    pub fn report(&self, names: &[String]) -> String {
        let per_frame = |total: u64| total as f64 / self.frames.max(1) as f64;
        let mut out = format!(
            "drawn per frame ({} frames, all passes, without UI): average {:.0} triangles, {:.1} draw calls",
            self.frames,
            per_frame(self.drawn.triangles),
            per_frame(self.drawn.draws)
        );
        for (name, histogram) in names.iter().zip(&self.rebuilds) {
            // Writing to a `String` cannot fail.
            let _ = match histogram.summary() {
                Some(s) => write!(
                    out,
                    "\nmesh rebuilds, {name}: {}, ms: average {:.3}, p99 {:.3}, max {:.3}",
                    s.count, s.average, s.p99, s.max
                ),
                None => write!(out, "\nmesh rebuilds, {name}: 0"),
            };
        }
        out
    }
}

/// What a closed window leaves behind.
#[derive(Debug, Default)]
pub struct RunReport {
    /// Wall-clock time between consecutive rendered frames (`--frames`), in milliseconds.
    pub frame_ms: Vec<f64>,
    /// Of the car renderer, if it was asked to measure.
    pub render: Option<Box<RenderStats>>,
    /// Of the car simulation, if it was asked to measure.
    pub sim: Option<Box<Profile>>,
    /// Names of the cars at the end, by index.
    pub car_names: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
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
        let mut first = Profile::default();
        first.record(Phase::Step, ms(2));
        first.record_nonzero(Phase::Crumple, Duration::ZERO);
        let mut second = Profile::default();
        second.record(Phase::Step, ms(4));
        first.add(&second);
        let step = first.summary(Phase::Step).expect("recorded");
        assert_eq!((step.count, step.average, step.max), (2, 3.0, 4.0));
        assert_eq!(first.summary(Phase::Crumple), None);
        let report = first.report();
        assert!(report.contains("step: total"), "{report}");
        assert!(!report.contains("crumple"), "{report}");
        // The enum and the list of all phases agree.
        assert!(Phase::ALL.iter().enumerate().all(|(i, &p)| p as usize == i));
    }

    #[test]
    fn render_stats_average_per_frame_and_name_the_cars() {
        let mut stats = RenderStats::default();
        // Before the first counted frame: the full build at load, left out.
        stats.rebuild(1, ms(100));
        for triangles in [100, 300] {
            let mut drawn = DrawCount::default();
            drawn.draw(triangles, 2);
            stats.frame(drawn);
        }
        stats.rebuild(0, ms(5));
        let names = ["sedan 1".to_string(), "crossover 1".to_string()];
        let report = stats.report(&names);
        assert!(
            report.contains("average 400 triangles, 1.0 draw calls"),
            "{report}"
        );
        assert!(report.contains("sedan 1: 1, ms: average 5.000"), "{report}");
        assert!(report.contains("crossover 1: 0"), "{report}");
    }
}
