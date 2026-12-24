//! Wreck minute: knock down every crate of the level with the car in 30 seconds. A game on
//! the engine and the cars that uses only what they give games.
//!
//! The crates are the movable models of the level. The game finds them by the zone `arena`:
//! whatever enters it and is not a car is a crate. A crate is down once it is more than
//! `MOVED` metres from where it stood when the try began, or leans more than `TILTED`
//! degrees from how it stood; it stays down.

mod autopilot;

use std::fmt::Write as _;
use std::path::Path;

use cars::game::{CarCommands, CarInput, CarQueries, Cars};
use engine::{
    Effect, Emitter, Error, Event, Game, ObjectId, ParticleShape, ParticleView, Place, PlayerId,
    Pose, Program, Setup, Tick, TimerId, Ui, Vec3,
};

/// The level in the game's folder `levels`.
pub const LEVEL: &str = "wreck-minute";
/// The time of a try.
pub const SECONDS: f32 = 30.0;
/// A crate that is this far from its place is down, in metres.
pub const MOVED: f32 = 0.5;
/// A crate that leans this much is down, in degrees.
pub const TILTED: f32 = 35.0;

const ZONE: &str = "arena";
const HOW_TO: &str = "Knock down all crates. W/S drive, A/D steer, Space brakes, R restarts.";

/// Where a try stands.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Phase {
    /// Until the first input of the driver.
    #[default]
    Waiting,
    Playing(TimerId),
    Won {
        /// Seconds from the first input to the last crate.
        time: f32,
    },
    Lost,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Crate {
    id: ObjectId,
    /// Where it stood when the try began.
    start: Pose,
    down: bool,
}

impl Crate {
    fn has_fallen(&self, now: Pose) -> bool {
        let up = (now.rotation * self.start.rotation.inverse()) * Vec3::Y;
        now.position.distance(self.start.position) > MOVED
            || up.angle_between(Vec3::Y) > TILTED.to_radians()
    }
}

#[derive(Debug, Default)]
pub struct WreckMinute {
    level: &'static str,
    /// The game drives by itself (`--demo` and tests).
    demo: bool,
    autopilot: autopilot::Autopilot,
    car: Option<ObjectId>,
    cars: Vec<ObjectId>,
    crates: Vec<Crate>,
    phase: Phase,
    down: usize,
    /// How often a try began.
    pub starts: u32,
    // Texts of the UI, made when what they say changes.
    count_text: String,
    time_text: String,
    end_text: String,
    shown_count: Option<(usize, usize)>,
    shown_tenths: Option<u32>,
}

impl WreckMinute {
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

    /// The game drives the car itself.
    pub fn demo(mut self) -> Self {
        self.demo = true;
        self
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    /// Crates that are down and crates of the level.
    pub fn count(&self) -> (usize, usize) {
        (self.down, self.crates.len())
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
            let standing = self.crates.iter().filter(|c| !c.down);
            let targets = standing.filter_map(|c| Some(cx.pose(c.id)?.position));
            return self.autopilot.drive(pose, speed, targets);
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

    /// Before the try: what was added to or taken from the level is followed, and where the
    /// crates rest now is where they start.
    fn settle(&mut self, cx: &Tick) {
        self.crates.retain_mut(|c| match cx.pose(c.id) {
            Some(pose) => {
                c.start = pose;
                true
            }
            None => false,
        });
    }

    fn knock_down(&mut self, cx: &Tick) {
        for c in self.crates.iter_mut().filter(|c| !c.down) {
            // One that is gone is down, too.
            if cx.pose(c.id).is_none_or(|now| c.has_fallen(now)) {
                c.down = true;
                self.down += 1;
            }
        }
    }

    fn win(&mut self, cx: &mut Tick, timer: TimerId) {
        let time = SECONDS - cx.time_left(timer);
        cx.stop_timer(timer);
        self.phase = Phase::Won { time };
        self.end_text.clear();
        let _ = write!(
            self.end_text,
            "All {} crates down in {time:.1} s",
            self.crates.len()
        );
        self.celebrate(cx);
    }

    fn lose(&mut self) {
        self.phase = Phase::Lost;
        self.end_text.clear();
        let _ = write!(
            self.end_text,
            "{} / {} crates down",
            self.down,
            self.crates.len()
        );
    }

    /// Confetti over the car for a few seconds.
    fn celebrate(&self, cx: &mut Tick) {
        let Some(car) = self.car.and_then(|car| cx.pose(car)) else {
            return;
        };
        for offset in [Vec3::new(-4.0, 4.0, 0.0), Vec3::new(4.0, 4.0, 0.0)] {
            let emitter = Emitter {
                seconds: Some(3.0),
                ..Emitter::at(car.position + offset, 150.0)
            };
            // Effects are for the eyes: one that fails is reported and the game goes on.
            if let Err(error) = cx.start_emitter_of(&CONFETTI, emitter) {
                eprintln!("error: {error}");
            }
        }
    }

    fn refresh_texts(&mut self, cx: &Tick) {
        let count = self.count();
        if self.shown_count != Some(count) {
            self.shown_count = Some(count);
            self.count_text.clear();
            let _ = write!(self.count_text, "Crates down: {} / {}", count.0, count.1);
        }
        let left = match self.phase {
            Phase::Waiting => SECONDS,
            Phase::Playing(timer) => cx.time_left(timer),
            Phase::Won { time } => SECONDS - time,
            Phase::Lost => 0.0,
        };
        let tenths = (left * 10.0).ceil() as u32;
        if self.shown_tenths != Some(tenths) {
            self.shown_tenths = Some(tenths);
            self.time_text.clear();
            let _ = write!(self.time_text, "{}.{} s", tenths / 10, tenths % 10);
        }
    }
}

impl Game for WreckMinute {
    fn load(&mut self, cx: &mut Setup) -> Result<(), Error> {
        cx.level(self.level)
    }

    fn start(&mut self, cx: &mut Tick) {
        self.car = cx.driven_car();
        self.cars = cx.cars();
        self.crates.clear();
        self.phase = Phase::Waiting;
        self.down = 0;
        self.shown_count = None;
        self.shown_tenths = None;
        self.autopilot = autopilot::Autopilot::default();
        self.starts += 1;
        if let Some(car) = self.car {
            cx.follow(car);
        }
        if cx.zone(ZONE).is_none() {
            eprintln!("error: the level has no zone \"{ZONE}\", so no crates are found");
        }
        self.refresh_texts(cx);
    }

    fn event(&mut self, cx: &mut Tick, event: Event) {
        match event {
            Event::ZoneEntered { zone, object }
                if self.phase == Phase::Waiting && cx.zone(ZONE) == Some(zone) =>
            {
                let new = !self.crates.iter().any(|c| c.id == object);
                if new
                    && !self.cars.contains(&object)
                    && let Some(start) = cx.pose(object)
                {
                    let down = false;
                    self.crates.push(Crate {
                        id: object,
                        start,
                        down,
                    });
                }
            }
            Event::TimerDone(done) if self.phase == Phase::Playing(done) => {
                // The last crate may have fallen in the last step.
                self.knock_down(cx);
                if self.down == self.crates.len() {
                    self.win(cx, done);
                } else {
                    self.lose();
                }
            }
            _ => {}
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
                self.settle(cx);
                if input != CarInput::default() && !self.crates.is_empty() {
                    self.phase = Phase::Playing(cx.start_timer(SECONDS));
                }
            }
            Phase::Playing(timer) => {
                self.knock_down(cx);
                if self.down == self.crates.len() {
                    self.win(cx, timer);
                }
            }
            Phase::Won { .. } | Phase::Lost => {
                input = CarInput {
                    handbrake: true,
                    ..CarInput::default()
                };
            }
        }
        if let Some(car) = self.car {
            cx.drive(car, input);
        }
        self.refresh_texts(cx);
    }

    fn ui(&self, cx: &mut Ui) {
        cx.panel(Place::TopLeft, |panel| panel.title(&self.count_text));
        cx.panel(Place::Top, |panel| panel.title(&self.time_text));
        cx.panel(Place::Bottom, |panel| panel.text(HOW_TO));
        let heading = match self.phase {
            Phase::Won { .. } => "You win!",
            Phase::Lost => "Time's up",
            Phase::Waiting | Phase::Playing(_) => return,
        };
        cx.panel(Place::Centre, |panel| {
            panel.title(heading);
            panel.text(&self.end_text);
            panel.button("restart", "Restart (R)");
        });
    }
}

/// The program of the game, with its levels and the assets of the repository.
pub fn program() -> Program {
    let game = Path::new(env!("CARGO_MANIFEST_DIR"));
    Program::new("Wreck minute")
        .module(Cars::new())
        .assets(game.join("../../assets"))
        .levels(game.join("levels"))
        .action("gas", &["W", "Up"])
        .action("reverse", &["S", "Down"])
        .action("left", &["A", "Left"])
        .action("right", &["D", "Right"])
        .action("brake", &["Space"])
        .action("restart", &["R"])
}

/// Each piece of confetti has its own bright colour and sways as it falls.
fn flutter(particle: &mut ParticleView) {
    const COLOURS: [[f32; 4]; 4] = [
        [0.9, 0.05, 0.1, 1.0],
        [1.0, 0.7, 0.0, 1.0],
        [0.05, 0.7, 0.15, 1.0],
        [0.05, 0.25, 1.0, 1.0],
    ];
    particle.colour = COLOURS[(particle.random() * 4.0) as usize % 4];
    let phase = particle.age() * 6.0 + particle.random() * 20.0;
    let sway = Vec3::new(phase.sin(), 0.0, phase.cos());
    particle.velocity += sway * (6.0 * particle.dt());
}

const CONFETTI: Effect = Effect {
    speed: [3.0, 9.0],
    spread: 1.0,
    lifetime: [2.0, 3.5],
    size: [0.07, 0.14],
    gravity: 0.35,
    drag: 1.2,
    bounce: 0.1,
    shape: ParticleShape::Shard,
    behaviour: Some(flutter),
    ..Effect::SHARDS
};
