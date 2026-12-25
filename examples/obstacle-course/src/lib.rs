//! Obstacle course: drive from the start to the finish against the clock, through the
//! checkpoints in their order. A game on the engine and the cars that uses only what they
//! give games.
//!
//! The course is the level: the car stands at the start, and the zones `checkpoint 1`,
//! `checkpoint 2`, ... (as many as there are) and `finish` say where it has to go.

mod autopilot;
mod rules;

use std::fmt::Write as _;

use cars::game::{CarCommands, CarInput, CarQueries, Cars};
use engine::{
    Effect, Emitter, EmitterId, Error, Event, Game, ObjectId, ParticleShape, Place, PlayerId,
    Program, Setup, Tick, Ui, Vec3,
};

pub use rules::{Entered, Order, best_time, is_record};

/// The level in the game's folder `levels`.
pub const LEVEL: &str = "obstacle-course";
/// The name of the best time in the saved progress.
pub const BEST: &str = "best";

const HOW_TO: &str = "Pass the lights in order. W/S drive, A/D steer, Space brakes, R restarts.";

/// Where a run stands.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Phase {
    /// Until the first input of the driver.
    #[default]
    Waiting,
    Driving {
        /// `Tick::time` of the first input.
        since: f32,
    },
    Finished {
        /// Seconds from the first input to the finish.
        time: f32,
        /// Whether it is the best time so far.
        record: bool,
    },
}

#[derive(Debug, Default)]
pub struct ObstacleCourse {
    level: &'static str,
    /// The game drives by itself (`--demo` and tests).
    demo: bool,
    autopilot: autopilot::Autopilot,
    car: Option<ObjectId>,
    car_position: Vec3,
    /// The checkpoints in their order and then the finish; empty if the level has no finish.
    targets: Vec<ObjectId>,
    order: Order,
    phase: Phase,
    /// The car came somewhere before it passed what comes first.
    missed: bool,
    best: Option<f32>,
    /// The light over the next target.
    beacon: Option<EmitterId>,
    /// How often a run began.
    pub starts: u32,
    // Texts of the UI, made when what they say changes.
    progress_text: String,
    time_text: String,
    best_text: String,
    end_text: String,
    shown_tenths: Option<u32>,
}

impl ObstacleCourse {
    pub fn new() -> Self {
        Self::on(LEVEL)
    }

    /// The game on another level of its folder.
    pub fn on(level: &'static str) -> Self {
        Self {
            level,
            ..Self::default()
        }
    }

    /// The game drives the car itself, along the route of the shipped level.
    pub fn demo(mut self) -> Self {
        self.demo = true;
        self
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    /// Checkpoints passed and checkpoints of the level.
    pub fn progress(&self) -> (usize, usize) {
        self.order.progress()
    }

    /// The best time there is, in seconds.
    pub fn best(&self) -> Option<f32> {
        self.best
    }

    /// Whether the car has come to a place before its turn, and not yet to the right one.
    pub fn missed(&self) -> bool {
        self.missed
    }

    /// Where the car was at the start of the last step.
    pub fn car_position(&self) -> Vec3 {
        self.car_position
    }

    fn input(&mut self, cx: &Tick) -> CarInput {
        if self.demo {
            let Some(car) = self.car else {
                return CarInput::default();
            };
            let Some(pose) = cx.pose(car) else {
                return CarInput::default();
            };
            let speed = cx.car_speed(car).unwrap_or(0.0);
            return self.autopilot.drive(pose, speed);
        }
        let down = |action| cx.down(PlayerId::FIRST, action);
        CarInput {
            throttle: down("gas"),
            reverse: down("reverse"),
            left: down("left"),
            right: down("right"),
            handbrake: down("brake"),
        }
    }

    /// The zones of the course as the level has them.
    fn find_targets(&mut self, cx: &Tick) {
        self.targets.clear();
        let mut name = String::new();
        for number in 1.. {
            name.clear();
            let _ = write!(name, "checkpoint {number}");
            let Some(zone) = cx.zone(&name) else {
                break;
            };
            self.targets.push(zone);
        }
        self.order = Order::new(self.targets.len());
        match cx.zone("finish") {
            Some(finish) => self.targets.push(finish),
            None => {
                eprintln!("error: the level has no zone \"finish\", so it cannot be finished");
                self.targets.clear();
                self.order = Order::default();
            }
        }
    }

    /// Moves the light to the next target, or puts it out after the finish.
    fn light_next(&mut self, cx: &mut Tick) {
        if let Some(beacon) = self.beacon.take() {
            cx.stop_emitter(beacon);
        }
        if matches!(self.phase, Phase::Finished { .. }) {
            return;
        }
        let (passed, _) = self.order.progress();
        let Some(zone) = self.targets.get(passed).and_then(|&zone| cx.pose(zone)) else {
            return;
        };
        let at = Vec3::new(zone.position.x, 0.1, zone.position.z);
        // Effects are for the eyes: one that fails is reported and the game goes on.
        match cx.start_emitter_of(&BEACON, Emitter::at(at, 160.0)) {
            Ok(beacon) => self.beacon = Some(beacon),
            Err(error) => eprintln!("error: {error}"),
        }
    }

    fn finish(&mut self, cx: &mut Tick, since: f32) {
        let time = cx.time() - since;
        let record = is_record(self.best, time);
        self.phase = Phase::Finished { time, record };
        self.end_text.clear();
        let _ = write!(self.end_text, "Your time: {time:.2} s");
        if record {
            self.best = Some(time);
            self.write_best_text();
            // A time that cannot be written is reported and the game goes on.
            if let Err(error) = cx.save(BEST, time).and_then(|()| cx.write_save()) {
                eprintln!("error: {error}");
            }
        }
    }

    fn write_best_text(&mut self) {
        self.best_text.clear();
        let _ = match self.best {
            Some(best) => write!(self.best_text, "Best: {best:.2} s"),
            None => write!(self.best_text, "Best: none yet"),
        };
    }

    fn write_progress_text(&mut self) {
        let (passed, all) = self.order.progress();
        self.progress_text.clear();
        let _ = write!(self.progress_text, "Checkpoints: {passed} / {all}");
    }

    fn refresh_time(&mut self, cx: &Tick) {
        let seconds = match self.phase {
            Phase::Waiting => 0.0,
            Phase::Driving { since } => cx.time() - since,
            Phase::Finished { time, .. } => time,
        };
        let tenths = (seconds * 10.0) as u32;
        if self.shown_tenths != Some(tenths) {
            self.shown_tenths = Some(tenths);
            self.time_text.clear();
            let _ = write!(self.time_text, "{}.{} s", tenths / 10, tenths % 10);
        }
    }
}

impl Game for ObstacleCourse {
    fn load(&mut self, cx: &mut Setup) -> Result<(), Error> {
        cx.level(self.level)
    }

    fn start(&mut self, cx: &mut Tick) {
        self.car = cx.driven_car();
        self.phase = Phase::Waiting;
        self.missed = false;
        self.autopilot = autopilot::Autopilot::default();
        // The restart has ended all emitters.
        self.beacon = None;
        self.shown_tenths = None;
        self.starts += 1;
        if let Some(car) = self.car {
            cx.follow(car);
        }
        self.best = best_time(cx.saved(BEST).and_then(|value| value.as_number()));
        self.find_targets(cx);
        self.light_next(cx);
        self.write_best_text();
        self.write_progress_text();
        self.refresh_time(cx);
    }

    fn event(&mut self, cx: &mut Tick, event: Event) {
        let Event::ZoneEntered { zone, object } = event else {
            return;
        };
        let Phase::Driving { since } = self.phase else {
            return;
        };
        if Some(object) != self.car {
            return;
        }
        let Some(index) = self.targets.iter().position(|&target| target == zone) else {
            return;
        };
        match self.order.enter(index) {
            Entered::Passed => {
                self.missed = false;
                self.write_progress_text();
                self.light_next(cx);
            }
            Entered::Finished => {
                self.missed = false;
                self.finish(cx, since);
                self.light_next(cx);
            }
            Entered::TooSoon => self.missed = true,
            Entered::Nothing => {}
        }
    }

    fn tick(&mut self, cx: &mut Tick) {
        if cx.pressed(PlayerId::FIRST, "restart") {
            cx.restart_level();
            return;
        }
        let mut input = self.input(cx);
        match self.phase {
            Phase::Waiting => {
                if input.throttle || input.reverse || input.left || input.right {
                    self.phase = Phase::Driving { since: cx.time() };
                }
            }
            Phase::Driving { .. } => {}
            Phase::Finished { .. } => {
                input = CarInput {
                    handbrake: true,
                    ..CarInput::default()
                };
            }
        }
        if let Some(car) = self.car {
            if let Some(pose) = cx.pose(car) {
                self.car_position = pose.position;
            }
            cx.drive(car, input);
        }
        self.refresh_time(cx);
    }

    fn ui(&self, cx: &mut Ui) {
        cx.panel(Place::TopLeft, |panel| panel.title(&self.progress_text));
        cx.panel(Place::Top, |panel| panel.title(&self.time_text));
        cx.panel(Place::TopRight, |panel| panel.title(&self.best_text));
        cx.panel(Place::Bottom, |panel| panel.text(HOW_TO));
        match self.phase {
            Phase::Finished { record, .. } => cx.panel(Place::Centre, |panel| {
                panel.title(if record {
                    "New best time!"
                } else {
                    "Finished!"
                });
                panel.text(&self.end_text);
                panel.button("restart", "Restart (R)");
            }),
            Phase::Driving { .. } if self.missed => cx.panel(Place::Centre, |panel| {
                panel.text("You missed a checkpoint: go back to the light.");
            }),
            Phase::Waiting | Phase::Driving { .. } => {}
        }
    }
}

/// The program of the game, with its levels. Both they and the assets are found above the
/// program or the current directory, in the repository and in a copy of it.
pub fn program() -> Program {
    Program::new("Obstacle course")
        .module(Cars::new())
        .find_levels("examples/obstacle-course/levels")
        .action("gas", &["W", "Up"])
        .action("reverse", &["S", "Down"])
        .action("left", &["A", "Left"])
        .action("right", &["D", "Right"])
        .action("brake", &["Space"])
        .action("restart", &["R"])
}

/// A column of green light that rises where the car has to go next.
const BEACON: Effect = Effect {
    speed: [2.0, 3.5],
    spread: 0.05,
    lifetime: [1.2, 1.8],
    size: [0.3, 0.55],
    colour: [[0.2, 1.0, 0.35, 1.0], [0.05, 0.6, 0.9, 0.0]],
    gravity: 0.0,
    drag: 0.0,
    bounce: 0.0,
    shape: ParticleShape::Spark,
    ..Effect::SPARKS
};
