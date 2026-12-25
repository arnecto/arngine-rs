//! Runs of the car scene with an input for each player in every tick: scripted, from an
//! input log (`--record`, `--replay`), or those of a network game (`net_run`).

use std::path::Path;

use cars::car::state::Component;
use cars::car::{CarSim, CarsView, MAX_CARS};
use cars::input_log::{HASH_EVERY, InputLog, Sample, sample};
use cars::players::{PlayerInput, Players, Track, scripted_player_input};
use cars::scene_file::SceneData;

/// A scene that runs, and what is written down of it.
pub struct CarRun<T = CarSim> {
    pub sim: T,
    pub players: Players,
    pub log: Option<InputLog>,
}

impl<T: Track> CarRun<T> {
    /// A run of `sim`, which has just started, with the players in their cars.
    pub fn new(sim: T, players: Players) -> Self {
        Self {
            sim,
            players,
            log: None,
        }
    }

    /// Writes the run down from now on. `scene` is what `sim` was started from, `content` its
    /// `content_hash`.
    pub fn record(&mut self, scene: SceneData, content: u64) {
        self.log = Some(InputLog::new(scene, content, self.players.cars()));
    }

    /// Runs one tick with the input of each player.
    pub fn step(&mut self, inputs: &[PlayerInput]) {
        self.players.step(&mut self.sim, inputs);
        if let Some(log) = &mut self.log {
            log.push(inputs);
            // A tick number of the network, so a run of a log is no longer than one.
            let ticks = log.ticks() as u32;
            if ticks.is_multiple_of(HASH_EVERY) {
                log.add_sample(sample(self.sim.view(), ticks));
            }
        }
    }

    /// The state now, which goes into the log as well if it is recorded.
    pub fn sample_now(&mut self) -> Sample {
        let ticks = self.log.as_ref().map_or(0, |log| log.ticks() as u32);
        let now = sample(self.sim.view(), ticks);
        if let Some(log) = &mut self.log
            && log.sample(ticks).is_none()
        {
            log.add_sample(now.clone());
        }
        now
    }

    /// Runs `ticks` ticks with the scripted input of each player.
    pub fn run_script(&mut self, ticks: u64) {
        let count = self.players.cars().len();
        let mut inputs = [PlayerInput::default(); MAX_CARS];
        for tick in 0..ticks {
            for (player, input) in inputs[..count].iter_mut().enumerate() {
                *input = scripted_player_input(player, tick);
            }
            self.step(&inputs[..count]);
        }
    }
}

/// Where a run of a log first left what the log says.
#[derive(Debug, PartialEq)]
pub struct Difference {
    pub ticks: u32,
    /// By the index of the car.
    pub parts: Vec<(usize, Component)>,
}

/// What came of a run of a log.
#[derive(Debug, Default, PartialEq)]
pub struct Replay {
    pub ticks: usize,
    /// The recorded hashes that were compared.
    pub compared: usize,
    pub first: Option<Difference>,
}

/// Runs the first `ticks` ticks of `log`, at most all, in `sim`, which was started with its
/// scene.
pub fn replay(sim: &mut CarSim, log: &InputLog, ticks: u64) -> Result<Replay, String> {
    let players = Players::with_cars(&*sim, log.cars().to_vec()).map_err(|e| e.to_string())?;
    let mut result = Replay {
        ticks: log
            .ticks()
            .min(usize::try_from(ticks).unwrap_or(usize::MAX)),
        ..Replay::default()
    };
    let mut samples = log.samples().iter().peekable();
    let mut inputs = [PlayerInput::default(); MAX_CARS];
    let inputs = &mut inputs[..players.cars().len()];
    for tick in 0..=result.ticks {
        // Before the tick, so that also a hash of the start is compared.
        while let Some(recorded) = samples.next_if(|sample| sample.ticks as usize <= tick) {
            let parts = sim.component_hashes().differences(&recorded.hashes);
            result.compared += 1;
            if !parts.is_empty() && result.first.is_none() {
                result.first = Some(Difference {
                    ticks: recorded.ticks,
                    parts,
                });
            }
        }
        if tick == result.ticks {
            break;
        }
        for (player, input) in inputs.iter_mut().enumerate() {
            // Every tick below `ticks` is in the log.
            *input = log.input(player, tick).unwrap_or_default();
        }
        players.step(sim, inputs);
    }
    Ok(result)
}

/// The line or lines that say what came of a run of a log.
pub fn replay_report(sim: &CarSim, replay: &Replay) -> String {
    let Replay {
        ticks,
        compared,
        first,
    } = replay;
    let Some(difference) = first else {
        return format!("replay: {ticks} ticks, all {compared} recorded hashes are the same");
    };
    let mut text = format!(
        "replay: {ticks} ticks, the state differs from the log after {} ticks:",
        difference.ticks
    );
    for line in part_lines(sim.view(), &difference.parts) {
        text += &format!("\n  {line}");
    }
    text
}

/// A line for each car that has something in `parts`, with what it is.
pub fn part_lines(cars: CarsView<'_>, parts: &[(usize, Component)]) -> Vec<String> {
    let lines = (0..cars.car_count()).filter_map(|car| {
        let of_car = parts.iter().filter(|(at, _)| *at == car);
        let names: Vec<&str> = of_car.map(|(_, part)| part.name()).collect();
        (!names.is_empty()).then(|| format!("{}: {}", cars.car_name(car), names.join(", ")))
    });
    lines.collect()
}

/// Writes `log` to `path` and says so.
pub fn save_log(log: &InputLog, path: &Path) -> Result<(), String> {
    log.save(path)
        .map_err(|error| format!("cannot write the input log {}: {error}", path.display()))?;
    println!("input log: {}", path.display());
    Ok(())
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use glam::Vec3;

    pub fn scene() -> SceneData {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scenes/test-two-head-on.json");
        cars::scene_file::load_file(&path).expect("a shipped scene")
    }

    /// The scene started with the shipped models and car data.
    pub fn started() -> CarSim {
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let scene = scene();
        let mut load = Default::default();
        crate::car_scene(scene.driven_type(), Some(&scene), Some(assets), &mut load).0
    }

    fn recorded(ticks: u64) -> CarRun {
        let sim = started();
        let players = Players::of(&sim, 2).expect("two cars");
        let mut run = CarRun::new(sim, players);
        run.record(scene(), 0);
        run.run_script(ticks);
        run
    }

    #[test]
    fn a_log_runs_again_to_the_same_state() {
        let run = recorded(200);
        assert!(run.sim.cars().all(|car| car.damage_version() > 0));
        let log = run.log.expect("recorded");
        let mut again = started();
        let result = replay(&mut again, &log, u64::MAX).expect("its cars are there");
        assert_eq!((result.ticks, result.compared), (200, 6));
        assert_eq!(result.first, None);
        assert_eq!(again.state_hash(), run.sim.state_hash());
        assert!(replay_report(&again, &result).contains("all 6"));
        // A part of it.
        let mut part = started();
        let result = replay(&mut part, &log, 65).expect("its cars are there");
        assert_eq!((result.ticks, result.compared), (65, 2));
        assert_eq!(part.world().ticks(), 65);
    }

    #[test]
    fn a_run_that_leaves_the_log_says_where() {
        let log = recorded(200).log.expect("recorded");
        let mut other = started();
        // The second car is a little faster.
        assert!(other.set_driven(1));
        let (velocity, _) = other.car_velocity();
        other.launch(velocity * 1.0001 + Vec3::ZERO);
        let result = replay(&mut other, &log, u64::MAX).expect("its cars are there");
        let first = result.first.as_ref().expect("a difference");
        assert_eq!(first.ticks, 30);
        assert_eq!(
            first.parts,
            [(1, Component::Motion), (1, Component::Wheels)]
        );
        let report = replay_report(&other, &result);
        assert!(
            report.contains("after 30 ticks:\n  crossover 1: motion, wheels"),
            "{report}"
        );
    }
}
