//! What the car scene measures for `--frames` and `--profile`: the CPU times of its phases,
//! triangle and draw call counts and mesh rebuilds.

use std::fmt::Write as _;
use std::time::Duration;

use crate::car::MAX_CARS;
use engine::module::profile::{self, Histogram, Phases};
use engine::module::stats::DrawCount;

pub type Profile = profile::Profile<Phase>;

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

impl Phases for Phase {
    const ALL: &'static [Self] = &[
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

    fn index(self) -> usize {
        self as usize
    }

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

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    #[test]
    fn the_enum_and_the_list_of_all_phases_agree() {
        assert!(Phase::ALL.iter().enumerate().all(|(i, p)| p.index() == i));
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
