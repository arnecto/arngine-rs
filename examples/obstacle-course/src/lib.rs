//! Obstacle course: drive from the start to the finish against the clock, through the
//! checkpoints in their order. A game on the engine and the cars that uses only what they
//! give games.
//!
//! There are three levels, a menu to choose one of them and a table of the best times of
//! each.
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

pub use rules::{Entered, Order, TIMES, Times, best_time};

/// A level of the game: a file of its folder `levels`.
pub struct Level {
    pub file: &'static str,
    pub title: &'static str,
    /// The action that chooses it in the menu.
    action: &'static str,
    /// Its button in the menu, as it is and when the keys have chosen it.
    button: &'static str,
    chosen: &'static str,
    /// The way of `--demo` through it.
    route: &'static autopilot::Route,
}

/// From the easiest to the hardest.
pub const LEVELS: [Level; 3] = [
    Level {
        file: "obstacle-course",
        title: "Crates and pillars",
        action: "level1",
        button: "1  Crates and pillars",
        chosen: ">  1  Crates and pillars  <",
        route: &autopilot::CRATES_AND_PILLARS,
    },
    Level {
        file: "zigzag",
        title: "Zigzag",
        action: "level2",
        button: "2  Zigzag",
        chosen: ">  2  Zigzag  <",
        route: &autopilot::ZIGZAG,
    },
    Level {
        file: "spiral",
        title: "Spiral",
        action: "level3",
        button: "3  Spiral",
        chosen: ">  3  Spiral  <",
        route: &autopilot::SPIRAL,
    },
];

/// The first level.
pub const LEVEL: &str = LEVELS[0].file;
/// The name under which the game had one best time, of the first level, before it had a
/// table for each level. It is still read.
pub const BEST: &str = "best";

const HOW_TO: &str = "Pass the lights in order. W/S drive, A/D steer, Space brakes, R restarts.";
const MENU_KEYS: &str = "Click a level, or press 1-3, or W/S and Enter.";

/// The place of the level of this file in `LEVELS`.
fn index_of(file: &str) -> Option<usize> {
    LEVELS.iter().position(|level| level.file == file)
}

/// The saved table of a level.
fn times_of(cx: &Tick, file: &str) -> Times {
    let saved = cx.saved(&format!("times.{file}"));
    let times = saved
        .as_ref()
        .and_then(|value| value.as_text())
        .map(Times::from_saved)
        .unwrap_or_default();
    if times.best().is_some() || file != LEVEL {
        return times;
    }
    let mut old = Times::default();
    if let Some(best) = best_time(cx.saved(BEST).and_then(|value| value.as_number())) {
        old.add(best);
    }
    old
}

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
    autopilot: Option<autopilot::Autopilot>,
    /// Whether the menu of levels is open; the car waits meanwhile.
    menu: bool,
    /// The level of the menu that Enter opens.
    selected: usize,
    /// The level that the game has asked for and that has not started yet.
    changing: Option<usize>,
    /// A level could not be opened.
    failed: bool,
    car: Option<ObjectId>,
    car_position: Vec3,
    /// The checkpoints in their order and then the finish; empty if the level has no finish.
    targets: Vec<ObjectId>,
    order: Order,
    phase: Phase,
    /// The car came somewhere before it passed what comes first.
    missed: bool,
    /// The best times of the running level.
    table: Times,
    /// The light over the next target.
    beacon: Option<EmitterId>,
    /// How often a run began.
    pub starts: u32,
    // Texts of the UI, made when what they say changes.
    progress_text: String,
    time_text: String,
    best_text: String,
    end_text: String,
    /// The table of each level of `LEVELS`, as the menu shows it.
    menu_texts: [String; 3],
    shown_tenths: Option<u32>,
}

impl ObstacleCourse {
    pub fn new() -> Self {
        Self::on(LEVEL)
    }

    /// The game starts with the menu of levels.
    pub fn menu(mut self) -> Self {
        self.menu = true;
        self
    }

    /// Whether the menu of levels is open.
    pub fn in_menu(&self) -> bool {
        self.menu
    }

    /// The file of the running level.
    pub fn level(&self) -> &str {
        self.level
    }

    /// The game on another level of its folder.
    pub fn on(level: &'static str) -> Self {
        Self {
            level,
            ..Self::default()
        }
    }

    /// The game drives the car itself, along the route of the shipped level. A level that is
    /// none of `LEVELS` has the route of the first.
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
        self.table.best()
    }

    /// The best times of the running level.
    pub fn times(&self) -> &[f32] {
        self.table.as_slice()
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
            return match &mut self.autopilot {
                Some(autopilot) => autopilot.drive(pose, speed),
                None => CarInput::default(),
            };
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
        let place = self.table.add(time);
        let record = place == Some(0);
        self.phase = Phase::Finished { time, record };
        self.end_text.clear();
        let _ = write!(self.end_text, "Your time: {time:.2} s\n\nBest times");
        for (at, best) in self.table.as_slice().iter().enumerate() {
            let new = if place == Some(at) { "  < new" } else { "" };
            let _ = write!(self.end_text, "\n{}.  {best:.2} s{new}", at + 1);
        }
        if place.is_none() {
            return;
        }
        self.write_best_text();
        // A time that cannot be written is reported and the game goes on.
        let key = format!("times.{}", self.level);
        let saved = cx.save(&key, self.table.to_saved());
        if let Err(error) = saved.and_then(|()| cx.write_save()) {
            eprintln!("error: {error}");
        }
    }

    fn write_best_text(&mut self) {
        self.best_text.clear();
        let _ = match self.table.best() {
            Some(best) => write!(self.best_text, "Best: {best:.2} s"),
            None => write!(self.best_text, "Best: none yet"),
        };
    }

    /// The tables of all levels, for the menu.
    fn write_menu_texts(&mut self, cx: &Tick) {
        for (level, text) in LEVELS.iter().zip(&mut self.menu_texts) {
            let times = times_of(cx, level.file);
            text.clear();
            if times.best().is_none() {
                text.push_str("no times yet");
            }
            for (at, time) in times.as_slice().iter().enumerate() {
                let _ = match at {
                    0 => write!(text, "Best {time:.2} s"),
                    1 => write!(text, "   then {time:.2}"),
                    _ => write!(text, ", {time:.2}"),
                };
            }
        }
    }

    /// Opens the level at `index` of `LEVELS` from its beginning.
    fn open(&mut self, cx: &mut Tick, index: usize) {
        let Some(level) = LEVELS.get(index) else {
            return;
        };
        self.selected = index;
        self.failed = false;
        if level.file == self.level {
            self.menu = false;
            cx.restart_level();
            return;
        }
        // A file that cannot be loaded is reported by the engine, and `tick` comes again
        // without a `start`.
        match cx.change_level(level.file) {
            Ok(()) => self.changing = Some(index),
            Err(error) => {
                eprintln!("error: {error}");
                self.failed = true;
                self.menu = true;
            }
        }
    }

    fn open_menu(&mut self, cx: &mut Tick) {
        self.menu = true;
        cx.restart_level();
    }

    /// One step of the menu: the choice of a level.
    fn menu_tick(&mut self, cx: &mut Tick) {
        if let Some(car) = self.car {
            cx.drive(car, HELD);
        }
        let pressed = |action| cx.pressed(PlayerId::FIRST, action);
        if pressed("quit") {
            cx.quit();
            return;
        }
        let count = LEVELS.len();
        if pressed("gas") {
            self.selected = (self.selected + count - 1) % count;
        }
        if pressed("reverse") {
            self.selected = (self.selected + 1) % count;
        }
        let clicked = LEVELS.iter().position(|level| pressed(level.action));
        if let Some(index) = clicked.or_else(|| pressed("choose").then_some(self.selected)) {
            self.open(cx, index);
        }
    }

    /// The level after the running one, if there is one.
    fn next_level(&self) -> Option<usize> {
        index_of(self.level)
            .map(|index| index + 1)
            .filter(|&next| next < LEVELS.len())
    }

    fn menu_panel(&self, cx: &mut Ui) {
        cx.panel(Place::Centre, |panel| {
            panel.title("Obstacle course");
            for (index, level) in LEVELS.iter().enumerate() {
                let marked = index == self.selected;
                let button = if marked { level.chosen } else { level.button };
                panel.button(level.action, button);
                panel.text(&self.menu_texts[index]);
            }
            if self.failed {
                panel.text("The level could not be opened.");
            }
            panel.text(MENU_KEYS);
            panel.button("quit", "Quit");
        });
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
        if let Some(index) = self.changing.take() {
            self.level = LEVELS[index].file;
            self.menu = false;
        }
        let index = index_of(self.level);
        let route = LEVELS[index.unwrap_or(0)].route;
        self.autopilot = Some(autopilot::Autopilot::on(route));
        // The menu that is open keeps what the keys have chosen.
        if !self.menu {
            self.selected = index.unwrap_or(0);
        }
        // The restart has ended all emitters.
        self.beacon = None;
        self.shown_tenths = None;
        self.starts += 1;
        if let Some(car) = self.car {
            cx.follow(car);
        }
        self.table = times_of(cx, self.level);
        self.write_menu_texts(cx);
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
        // The level that was asked for has not started, so it could not be loaded.
        if self.changing.take().is_some() {
            self.failed = true;
            self.menu = true;
        }
        if self.menu {
            self.menu_tick(cx);
            return;
        }
        if cx.pressed(PlayerId::FIRST, "restart") {
            cx.restart_level();
            return;
        }
        if matches!(self.phase, Phase::Finished { .. }) {
            if cx.pressed(PlayerId::FIRST, "menu") {
                self.open_menu(cx);
                return;
            }
            if cx.pressed(PlayerId::FIRST, "next")
                && let Some(next) = self.next_level()
            {
                self.open(cx, next);
                return;
            }
        }
        let mut input = self.input(cx);
        match self.phase {
            Phase::Waiting => {
                if input.throttle || input.reverse || input.left || input.right {
                    self.phase = Phase::Driving { since: cx.time() };
                }
            }
            Phase::Driving { .. } => {}
            Phase::Finished { .. } => input = HELD,
        }
        if let Some(car) = self.car {
            if let Some(pose) = cx.pose(car) {
                self.car_position = pose.position;
            }
            cx.drive(car, input);
        }
        self.refresh_time(cx);
    }

    fn paused_tick(&mut self, cx: &mut Tick) {
        let pressed = |action| cx.pressed(PlayerId::FIRST, action);
        // The menu of levels has nothing to pause.
        if self.menu || pressed("resume") {
            cx.pause(false);
        } else if pressed("restart") {
            cx.restart_level();
        } else if pressed("menu") {
            self.open_menu(cx);
        } else if pressed("quit") {
            cx.quit();
        }
    }

    fn ui(&self, cx: &mut Ui) {
        if self.menu {
            self.menu_panel(cx);
            return;
        }
        cx.panel(Place::TopLeft, |panel| panel.title(&self.progress_text));
        cx.panel(Place::Top, |panel| panel.title(&self.time_text));
        cx.panel(Place::TopRight, |panel| panel.title(&self.best_text));
        cx.panel(Place::Bottom, |panel| panel.text(HOW_TO));
        // The pause menu has the middle of the window.
        if cx.paused() {
            return;
        }
        match self.phase {
            Phase::Finished { record, .. } => cx.panel(Place::Centre, |panel| {
                panel.title(if record {
                    "New best time!"
                } else {
                    "Finished!"
                });
                panel.text(&self.end_text);
                panel.button("restart", "Restart (R)");
                if self.next_level().is_some() {
                    panel.button("next", "Next level (N)");
                }
                panel.button("menu", "Menu (M)");
            }),
            Phase::Driving { .. } if self.missed => cx.panel(Place::Centre, |panel| {
                panel.text("You missed a checkpoint: go back to the light.");
            }),
            Phase::Waiting | Phase::Driving { .. } => {}
        }
    }

    fn pause_menu(&self, cx: &mut Ui) -> bool {
        // In the menu of levels the pause ends with the next step.
        if !self.menu {
            cx.panel(Place::Centre, |panel| {
                panel.title("Paused");
                if let Some(index) = index_of(self.level) {
                    panel.text(LEVELS[index].title);
                }
                panel.button("resume", "Resume (Esc)");
                panel.button("restart", "Restart (R)");
                panel.button("menu", "Menu (M)");
                panel.button("quit", "Quit");
            });
        }
        true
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
        .action("menu", &["M"])
        .action("next", &["N"])
        .action("choose", &["Enter"])
        .action("level1", &["1"])
        .action("level2", &["2"])
        .action("level3", &["3"])
        // For the buttons of the menus; Esc also resumes.
        .action("resume", &[])
        .action("quit", &[])
}

/// The input of a car that is to stay where it is.
const HELD: CarInput = CarInput {
    throttle: false,
    reverse: false,
    left: false,
    right: false,
    handbrake: true,
};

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
