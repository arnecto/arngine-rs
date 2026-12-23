//! Measures how the cars behave, headless and with the shipped car files, so that a change
//! of the physics can be compared before and after (`docs/PLAN_PHYSICS.md`, step 0). It
//! drives the real `CarSim` and changes nothing in it. Nothing is checked here: tests do
//! that. Runs of the same build print the same numbers, except for `cost`.
//!
//! ```text
//! cargo run --release -p engine --example physics_probe            (lists the sections)
//! cargo run --release -p engine --example physics_probe drops ramp (runs these two)
//! cargo run --release -p engine --example physics_probe all        (runs all, in seconds)
//! cargo run --release -p engine --example physics_probe --wheel-model own slip
//! ```
//!
//! `--wheel-model library` or `own` puts all cars on that model, whatever their files say.
//!
//! What each section shows is in `SECTIONS`. Units are in the output; g is 9.81 m/s^2 and a
//! step is 1/60 s.

use std::f32::consts::{FRAC_PI_2, PI};
use std::time::Instant;

use engine::assets;
use engine::car::{CAR_REST_HEIGHT, CarSim, GRAVITY, ObstacleKind, Pose, SimEvent};
use engine::car_model::CarLibrary;
use engine::car_params::{CarFiles, WheelModel};
use engine::car_type::CarType;
use engine::editor::Launch;
use engine::parts::PartState;
use engine::sim::DT;
use engine::vehicle::{CarInput, WHEEL_RADIUS};
use glam::{Quat, Vec3};

const IDLE: CarInput = CarInput {
    throttle: false,
    reverse: false,
    left: false,
    right: false,
    handbrake: false,
};
const THROTTLE: CarInput = CarInput {
    throttle: true,
    ..IDLE
};
const BRAKE: CarInput = CarInput {
    reverse: true,
    ..IDLE
};
const HANDBRAKE: CarInput = CarInput {
    handbrake: true,
    ..IDLE
};

/// A tyre deeper in the ground than this counts as sunk in (m).
const SUNK: f32 = 0.02;

type Section = (&'static str, &'static str, fn(&mut Bench));

const SECTIONS: &[Section] = &[
    (
        "straight",
        "acceleration, braking, handbrake and coasting on a straight line, both cars",
        |bench| CarType::ALL.into_iter().for_each(|t| straight(bench, t)),
    ),
    (
        "corner",
        "steady cornering, letting go of the steering, slides, both cars",
        |bench| CarType::ALL.into_iter().for_each(|t| corner(bench, t)),
    ),
    (
        "slip",
        "side force of the tyres against the slip angle",
        slip,
    ),
    (
        "lock",
        "full steering held at 20 to 120 km/h, with and without throttle, both cars",
        |bench| CarType::ALL.into_iter().for_each(|t| lock(bench, t)),
    ),
    (
        "catch",
        "a slide begun with the handbrake: hands off and caught from the keyboard, both cars",
        |bench| CarType::ALL.into_iter().for_each(|t| catch(bench, t)),
    ),
    (
        "wheels",
        "speed of the tyres against the car: starting off, braking, handbrake, both cars",
        |bench| CarType::ALL.into_iter().for_each(|t| wheels(bench, t)),
    ),
    (
        "rest",
        "creep on flat ground and on slopes with the handbrake, both cars",
        |bench| CarType::ALL.into_iter().for_each(|t| rest(bench, t)),
    ),
    ("bumps", "driving over a 6 cm high plank", bumps),
    (
        "drops",
        "falls onto the wheels: tyre depth in the ground, rebound, load, both cars",
        |bench| CarType::ALL.into_iter().for_each(|t| drops(bench, t)),
    ),
    (
        "ramp",
        "jumps off a ramp: flight, landing, tyre depth in the ground",
        ramp,
    ),
    ("walls", "hard straight hits on the wall", walls),
    (
        "taps",
        "slow to fast straight hits from right in front of the wall, both cars",
        taps,
    ),
    (
        "glance",
        "wall hits at an angle: speed kept along the wall, friction",
        glance,
    ),
    ("pillar", "hits on the thin pillar off centre", pillar),
    ("spin", "how long a yaw spin lasts", spin),
    (
        "slides",
        "slides on the roof and the side, rollovers",
        slides,
    ),
    ("parts", "flight and rest of parts that came off", parts),
    ("debris", "how soon the debris comes to rest", debris),
    ("cars", "a car hitting another one", cars),
    (
        "cost",
        "processor time of a step (run it alone, on a quiet machine)",
        cost,
    ),
];

fn main() {
    let mut names: Vec<String> = std::env::args().skip(1).collect();
    let mut model = None;
    if let Some(at) = names.iter().position(|name| name == "--wheel-model") {
        let value = names.drain(at..(at + 2).min(names.len())).nth(1);
        model = value.as_deref().and_then(WheelModel::from_name);
        if model.is_none() {
            eprintln!("--wheel-model needs one of: {}", WheelModel::names());
            std::process::exit(2);
        }
    }
    if names.is_empty() {
        println!("Give the sections to run, or `all`:");
        for (name, shows, _) in SECTIONS {
            println!("  {name:<9} {shows}");
        }
        return;
    }
    let unknown = |name: &&String| *name != "all" && SECTIONS.iter().all(|s| s.0 != **name);
    if let Some(name) = names.iter().find(unknown) {
        eprintln!("no section `{name}`; run without arguments for the list");
        std::process::exit(2);
    }
    let mut bench = Bench::new(model);
    for (name, _, run) in SECTIONS {
        if names.iter().any(|wanted| wanted == name || wanted == "all") {
            run(&mut bench);
        }
    }
}

/// The simulation with the shipped car files and models.
struct Bench {
    sim: CarSim,
    files: CarFiles,
    library: CarLibrary,
}

impl Bench {
    fn new(model: Option<WheelModel>) -> Self {
        let mut sim = CarSim::new();
        let files = CarFiles::start_with_model(assets::find_assets_dir(), &mut sim, model);
        for car_type in CarType::ALL {
            let model = files.params(car_type).wheel_model.name();
            println!("{} Wheel model: {model}.", files.status(car_type).text);
        }
        let library = CarLibrary::new(assets::find_assets_dir(), &sim);
        Self {
            sim,
            files,
            library,
        }
    }

    /// Starts a scene; the first car is driven.
    fn load(&mut self, cars: &[(CarType, Pose)], obstacles: &[(ObstacleKind, Pose)]) {
        self.library
            .provide(&mut self.sim, cars.iter().map(|car| car.0), &self.files);
        let cars: Vec<_> = (1..)
            .zip(cars)
            .map(|(number, &(car_type, pose))| (car_type, number, pose, Launch::default()))
            .collect();
        let obstacles: Vec<_> = (1..)
            .zip(obstacles)
            .map(|(number, &(kind, pose))| (kind, number, pose))
            .collect();
        self.sim.load(cars, 0, obstacles);
    }

    fn load_one(&mut self, car_type: CarType, pose: Pose, obstacles: &[(ObstacleKind, Pose)]) {
        self.load(&[(car_type, pose)], obstacles);
    }

    /// One car on flat ground at `x`, heading to -x, after a second at rest.
    fn load_settled(&mut self, car_type: CarType, x: f32, obstacles: &[(ObstacleKind, Pose)]) {
        self.load_one(car_type, standing(x, 0.0, heading_west()), obstacles);
        self.run(IDLE, 60);
    }

    fn run(&mut self, input: CarInput, steps: u32) {
        for _ in 0..steps {
            self.sim.step(input);
        }
    }

    /// Gives the car a level speed (km/h) in the direction it faces.
    fn launch_forward(&mut self, kmh: f32) {
        let ahead = self.forward();
        self.sim
            .launch(Vec3::new(ahead.x, 0.0, ahead.z).normalize() * (kmh / 3.6));
    }

    fn position(&self) -> Vec3 {
        self.sim.car_pose().position
    }

    fn rotation(&self) -> Quat {
        self.sim.car_pose().rotation
    }

    fn forward(&self) -> Vec3 {
        self.rotation() * Vec3::X
    }

    /// How upright the car is: 1 on its wheels, 0 on its side, -1 on its roof.
    fn upright(&self) -> f32 {
        (self.rotation() * Vec3::Y).y
    }

    fn velocity(&self) -> Vec3 {
        self.sim.car_velocity().0
    }

    fn speed(&self) -> f32 {
        self.velocity().length()
    }

    fn turning(&self) -> Vec3 {
        self.sim.car_velocity().1
    }

    /// Velocity in the car frame.
    fn own_velocity(&self) -> Vec3 {
        self.rotation().inverse() * self.velocity()
    }

    /// Angle between where the car faces and where it goes (degrees).
    fn slip_angle(&self) -> f32 {
        let velocity = self.own_velocity();
        velocity.z.atan2(velocity.x).to_degrees()
    }

    /// Degrees, positive with the nose up.
    fn pitch(&self) -> f32 {
        self.forward().y.asin().to_degrees()
    }

    /// Degrees, positive with the right side up.
    fn roll(&self) -> f32 {
        (self.rotation() * Vec3::Z).y.asin().to_degrees()
    }

    /// How far the lowest tyre is drawn below flat ground (m).
    fn tyre_depth(&self) -> f32 {
        largest(
            self.sim
                .hub_poses()
                .map(|hub| WHEEL_RADIUS - hub.position.y),
        )
    }

    /// Speed of the hardest impact reported in the last step, 0 without one.
    fn impact(&self) -> f32 {
        let speeds = self.sim.step_events().iter().map(|event| match event {
            SimEvent::Impact { speed, .. } => *speed,
            _ => 0.0,
        });
        speeds.fold(0.0, f32::max)
    }

    /// How far the most displaced point of the body has been pushed in (m).
    fn deepest_dent(&self) -> f32 {
        let points = self.sim.body_dented().iter().zip(self.sim.body_rest());
        points.map(|(a, b)| a.distance(*b)).fold(0.0, f32::max)
    }
}

/// How deep the lowest tyre was in flat ground, and for how many steps deeper than `SUNK`.
#[derive(Default)]
struct Depth {
    most: f32,
    steps: u32,
}

impl Depth {
    /// To be called after a step.
    fn add(&mut self, bench: &Bench) {
        let depth = bench.tyre_depth();
        self.most = self.most.max(depth);
        self.steps += u32::from(depth > SUNK);
    }

    fn text(&self) -> String {
        format!(
            "tyres {:.3} m in the ground, {} steps below {SUNK}",
            self.most, self.steps
        )
    }
}

fn at(x: f32, y: f32, z: f32, rotation: Quat) -> Pose {
    Pose {
        position: Vec3::new(x, y, z),
        rotation,
    }
}

/// A car at rest on flat ground.
fn standing(x: f32, z: f32, rotation: Quat) -> Pose {
    at(x, CAR_REST_HEIGHT, z, rotation)
}

fn heading_west() -> Quat {
    Quat::from_rotation_y(PI)
}

/// The wall, its face towards the car at x = 0.
fn wall() -> [(ObstacleKind, Pose); 1] {
    [(ObstacleKind::Wall, at(-0.5, 1.5, 0.0, Quat::IDENTITY))]
}

/// The ramp's plank with its lower edge on the ground and its middle at `x`.
fn slope(x: f32, degrees: f32, heading: Quat) -> (ObstacleKind, Pose) {
    let angle = degrees.to_radians();
    let rotation = heading * Quat::from_rotation_z(angle);
    (
        ObstacleKind::Ramp,
        at(x, 2.5 * angle.sin() + 0.03, 0.0, rotation),
    )
}

fn seconds(steps: usize) -> f32 {
    steps as f32 * DT
}

fn largest(values: impl IntoIterator<Item = f32>) -> f32 {
    values.into_iter().fold(f32::MIN, f32::max)
}

fn smallest(values: impl IntoIterator<Item = f32>) -> f32 {
    values.into_iter().fold(f32::MAX, f32::min)
}

fn straight(bench: &mut Bench, car_type: CarType) {
    println!("\n## straight line {car_type:?}");
    bench.load_settled(car_type, 95.0, &[]);
    let start = bench.position();
    let (mut to_50, mut to_100) = (None, None);
    let (mut lowest, mut highest) = (0_f32, 0_f32);
    for step in 0..900 {
        bench.sim.step(THROTTLE);
        let kmh = bench.speed() * 3.6;
        lowest = lowest.min(bench.pitch());
        highest = highest.max(bench.pitch());
        if kmh >= 50.0 {
            to_50.get_or_insert(seconds(step));
        }
        if kmh >= 100.0 {
            to_100.get_or_insert(seconds(step));
        }
        if bench.position().x < -90.0 {
            println!("end of ground at {:.1}s speed {kmh:.1} km/h", seconds(step));
            break;
        }
    }
    println!(
        "0-50 {to_50:?} s, 0-100 {to_100:?} s, dist {:.1}, pitch squat max {highest:.2} min {lowest:.2} deg",
        bench.position().distance(start)
    );
    for kmh in [50.0, 100.0] {
        for (name, input) in [("brake", BRAKE), ("handbrake", HANDBRAKE), ("coast", IDLE)] {
            slow_down(bench, car_type, kmh, name, input);
        }
    }
}

fn slow_down(bench: &mut Bench, car_type: CarType, kmh: f32, name: &str, input: CarInput) {
    bench.load_settled(car_type, 95.0, &[]);
    bench.launch_forward(kmh);
    bench.run(IDLE, 5);
    let (start, start_speed) = (bench.position(), bench.speed());
    let (mut dive, mut speed) = (0_f32, start_speed);
    let mut slowing = Vec::new();
    let (mut rolled, mut stopped) = (0.0, None);
    let mut wheel = bench.sim.wheel_poses()[2].rotation;
    while bench.own_velocity().x > 0.5 && slowing.len() < 600 {
        bench.sim.step(input);
        slowing.push((speed - bench.speed()) / DT);
        speed = bench.speed();
        dive = dive.min(bench.pitch());
        let now = bench.sim.wheel_poses()[2].rotation;
        let turned = wheel.angle_between(now).to_degrees();
        rolled += turned;
        if turned < 0.5 {
            stopped.get_or_insert(seconds(slowing.len()));
        }
        wheel = now;
        if bench.position().x < -98.0 {
            break;
        }
    }
    let end = bench.position();
    let time = seconds(slowing.len());
    let (mut lowest, mut highest) = (f32::MAX, f32::MIN);
    for _ in 0..120 {
        bench.sim.step(HANDBRAKE);
        lowest = lowest.min(bench.pitch());
        highest = highest.max(bench.pitch());
    }
    println!(
        "{name} from {kmh} (v0 {:.1}): {:.1} m, {time:.2} s, mean {:.2} m/s2, peak {:.2}, first steps {:.1?}, dive {dive:.2} deg, rock after stop {lowest:.2}..{highest:.2}, creep {:.3} m, rear wheel turned {rolled:.0} deg and stood still after {stopped:?} s, vend {speed:.2}",
        start_speed * 3.6,
        end.distance(start),
        (start_speed - speed) / time,
        largest(slowing.iter().copied()),
        &slowing[..slowing.len().min(4)],
        bench.position().distance(end),
    );
}

fn corner(bench: &mut Bench, car_type: CarType) {
    println!("\n## cornering, held full key, speed kept near target {car_type:?}");
    for kmh in [30.0, 50.0, 80.0, 110.0] {
        bench.load_one(car_type, standing(60.0, -50.0, heading_west()), &[]);
        bench.run(IDLE, 60);
        bench.launch_forward(kmh);
        let rates: Vec<f32> = (0..240)
            .map(|_| {
                bench.sim.step(CarInput {
                    left: true,
                    throttle: bench.speed() < kmh / 3.6,
                    ..IDLE
                });
                bench.turning().y
            })
            .collect();
        let steady = rates[180..].iter().sum::<f32>() / 60.0;
        let peak = largest(rates.iter().copied());
        let rise = rates
            .iter()
            .position(|rate| rate.abs() > 0.9 * steady.abs())
            .map(seconds);
        let speed = bench.speed();
        println!(
            "{kmh}: v {:.1} km/h, yaw rate {steady:.3} rad/s (peak {peak:.3}, 90% at {rise:?} s), lat acc {:.2} m/s2, radius {:.1} m, roll {:.2} deg, sideslip {:.2} deg",
            speed * 3.6,
            speed * steady.abs(),
            speed / steady.abs(),
            bench.roll(),
            bench.slip_angle(),
        );
        let mut steps = 0;
        while bench.turning().y.abs() > 0.05 && steps < 300 {
            bench.sim.step(IDLE);
            steps += 1;
        }
        println!("   release: yaw stops in {:.2} s", seconds(steps));
    }
    for degrees in [20.0, 45.0, 90.0] {
        thrown_sideways(bench, car_type, degrees);
    }

    bench.load_settled(car_type, 60.0, &[]);
    bench.launch_forward(60.0);
    let (mut turned, mut most) = (0.0, 0_f32);
    for _ in 0..120 {
        bench.sim.step(CarInput {
            left: true,
            ..HANDBRAKE
        });
        turned += bench.turning().y * DT;
        if bench.own_velocity().length() > 2.0 {
            most = most.max(bench.slip_angle().abs());
        }
    }
    println!(
        "handbrake turn 60 km/h 2 s: turned {:.0} deg, max slip {most:.0} deg, end {:.1} km/h",
        turned.to_degrees(),
        bench.speed() * 3.6
    );

    bench.load_settled(car_type, 60.0, &[]);
    bench.launch_forward(30.0);
    let mut most = 0_f32;
    for _ in 0..180 {
        bench.sim.step(CarInput {
            left: true,
            ..THROTTLE
        });
        most = most.max(bench.slip_angle().abs());
    }
    println!("full throttle + full lock from 30 km/h 3 s: max slip {most:.1} deg");
}

/// A car going 60 km/h in a direction that it does not face.
fn thrown_sideways(bench: &mut Bench, car_type: CarType, degrees: f32) {
    bench.load_settled(car_type, 60.0, &[]);
    let direction = Quat::from_rotation_y(degrees.to_radians()) * bench.forward();
    bench.sim.launch(direction * (60.0 / 3.6));
    let start = bench.position();
    let (mut steps, mut most_roll, mut slowing) = (0, 0_f32, 0.0);
    let mut slips = Vec::new();
    while steps < 600 {
        let before = bench.speed();
        bench.sim.step(IDLE);
        steps += 1;
        if steps == 10 {
            slowing = (before - bench.speed()) / DT;
        }
        most_roll = most_roll.max(bench.roll().abs());
        if steps % 10 == 0 && steps <= 60 {
            slips.push(format!("{:.0}", bench.slip_angle()));
        }
        if bench.own_velocity().z.abs() < 0.3 && steps > 5 {
            break;
        }
    }
    println!(
        "thrown at slip {degrees} deg, 60 km/h: slide over after {:.2} s, {:.1} m, speed then {:.1} km/h, decel@10 {slowing:.2}, max roll {most_roll:.1}, slip each 10 steps {slips:?}",
        seconds(steps),
        bench.position().distance(start),
        bench.speed() * 3.6,
    );
}

/// Holds full steering for 4 s: without pedals, with the throttle keeping the speed, and
/// with full throttle.
fn lock(bench: &mut Bench, car_type: CarType) {
    println!("\n## full steering held 4 s, largest angle between heading and travel {car_type:?}");
    for (name, throttle) in [
        ("no pedal", 0.0),
        ("speed kept", 1.0),
        ("full throttle", 100.0),
    ] {
        let mut course = Vec::new();
        for kmh in [20.0, 40.0, 60.0, 80.0, 100.0, 120.0] {
            bench.load_one(car_type, standing(60.0, -50.0, heading_west()), &[]);
            bench.run(IDLE, 60);
            bench.launch_forward(kmh);
            let mut most = 0_f32;
            for _ in 0..240 {
                bench.sim.step(CarInput {
                    left: true,
                    throttle: bench.speed() < throttle * kmh / 3.6,
                    ..IDLE
                });
                if bench.speed() > 2.0 {
                    most = most.max(bench.slip_angle().abs());
                }
            }
            course.push(format!("{kmh}: {most:.1}"));
        }
        println!("{name} (km/h: deg) {course:?}");
    }
}

/// Which way a driver with only the keys steers against a slide: into the direction of
/// travel, less while the car is already turning there.
fn against_the_slide(bench: &Bench) -> CarInput {
    let velocity = bench.own_velocity();
    // To the left, both; the angle is close enough to the ratio of the speeds.
    let travel = -velocity.z / velocity.x.abs().max(1.0);
    let wanted = travel - 0.15 * bench.turning().y;
    CarInput {
        left: wanted > 0.03,
        right: wanted < -0.03,
        ..IDLE
    }
}

/// How a slide went on after the handbrake was let go.
struct Slide {
    /// Slip angle when it was let go, and the largest (degrees).
    begun: f32,
    most: f32,
    /// Degrees turned on.
    turned: f32,
    /// When the car went straight for good (s), and how fast then (km/h).
    straight: Option<(f32, f32)>,
    key_changes: usize,
}

/// At 60 km/h, pulls the handbrake with left steering for `held` steps, then lets go of
/// both, or steers against the slide.
fn slide(bench: &mut Bench, car_type: CarType, held: u32, steers: bool) -> Slide {
    bench.load_settled(car_type, 60.0, &[]);
    bench.launch_forward(60.0);
    let provoke = CarInput {
        left: true,
        ..HANDBRAKE
    };
    bench.run(provoke, held);
    let begun = bench.slip_angle().abs();
    let (mut most, mut straight, mut turned) = (begun, None, 0.0);
    let (mut last, mut key_changes) = (IDLE, 0);
    for step in 1..=300 {
        let input = if steers {
            against_the_slide(bench)
        } else {
            IDLE
        };
        key_changes += usize::from(input != last);
        last = input;
        bench.sim.step(input);
        turned += bench.turning().y * DT;
        if bench.speed() < 2.0 {
            break;
        }
        let slip = bench.slip_angle().abs();
        most = most.max(slip);
        if slip > 3.0 || bench.turning().y.abs() > 0.1 {
            straight = None;
        } else {
            straight.get_or_insert((seconds(step), bench.speed() * 3.6));
        }
    }
    Slide {
        begun,
        most,
        turned: turned.to_degrees(),
        straight,
        key_changes,
    }
}

fn catch(bench: &mut Bench, car_type: CarType) {
    println!("\n## slide begun with handbrake and left at 60 km/h {car_type:?}");
    for (name, steers) in [("hands off", false), ("caught", true)] {
        for held in [15, 30, 45, 60] {
            let slide = slide(bench, car_type, held, steers);
            let outcome = match slide.straight {
                Some((time, kmh)) => format!("straight after {time:.2} s at {kmh:.0} km/h"),
                None => "not straight again".to_string(),
            };
            println!(
                "{:.2} s of handbrake, {name}: slip then {:.0}, at most {:.0} deg, turned on by {:.0} deg, {outcome}, {} key changes",
                seconds(held as usize),
                slide.begun,
                slide.most,
                slide.turned,
                slide.key_changes,
            );
        }
        // Facing less than 60 degrees away from where it goes, all the way.
        let mut longest = None;
        for held in 1..=90 {
            let slide = slide(bench, car_type, held as u32, steers);
            if slide.straight.is_none() || slide.most > 60.0 {
                break;
            }
            longest = Some((held, slide.most));
        }
        if let Some((held, most)) = longest {
            println!(
                "{name}: goes straight again after up to {:.2} s of handbrake, slip then at most {most:.0} deg",
                seconds(held)
            );
        }
    }
}

/// The slip angle is held by launching the car again before every step, so that only the
/// side speed lost in the step counts. The second line of a speed gives the car that loss
/// in advance, so that it has the slip angle at the end of the step instead.
fn slip(bench: &mut Bench) {
    println!("\n## side force against slip angle, held (mean of steps 40 to 59)");
    for (kmh, advance) in [20.0, 60.0, 100.0].map(|v| [(v, 0.0), (v, 1.0)]).concat() {
        let mut forces = Vec::new();
        for degrees in [
            0.5_f32, 1.0, 2.0, 3.0, 5.0, 6.0, 7.0, 8.0, 10.0, 12.0, 20.0, 45.0, 90.0,
        ] {
            bench.load_settled(CarType::Sedan, 60.0, &[]);
            let ahead = bench.forward();
            let travel = Quat::from_rotation_y(degrees.to_radians()) * ahead;
            let side = Quat::from_rotation_y(FRAC_PI_2) * ahead;
            let (mut sum, mut lost) = (0.0, Vec3::ZERO);
            for step in 0..60 {
                let fall = bench.velocity().y;
                let held = travel * (kmh / 3.6) + lost * advance;
                let held = Vec3::new(held.x, fall, held.z);
                bench.sim.launch_spinning(held, Vec3::ZERO);
                let before = bench.velocity();
                bench.sim.step(IDLE);
                lost = before - bench.velocity();
                if step >= 40 {
                    sum += lost.dot(side) / DT;
                }
            }
            forces.push(format!("{degrees}:{:.2}", sum / 20.0 / GRAVITY));
        }
        let when = ["start", "end"][usize::from(advance > 0.0)];
        println!("{kmh} km/h, angle at the {when} of the step (deg:g) {forces:?}");
    }
}

/// How the wheels turn against the car on a straight line, and what the tyres report as
/// sliding.
fn wheels(bench: &mut Bench, car_type: CarType) {
    println!("\n## speed of the tyres less that of the car (m/s) {car_type:?}");
    let runs = [
        ("full throttle from rest", 0.0, THROTTLE, 120),
        ("reverse from rest", 0.0, BRAKE, 120),
        ("brake from 100", 100.0, BRAKE, 240),
        ("handbrake from 50", 50.0, HANDBRAKE, 200),
        ("throttle on after 50", 50.0, THROTTLE, 60),
    ];
    for (name, kmh, input, steps) in runs {
        bench.load_settled(car_type, 60.0, &[]);
        if kmh > 0.0 {
            bench.launch_forward(kmh);
        }
        let mut course = Vec::new();
        let (mut least, mut most, mut sliding, mut back) = ([0_f32; 2], [0_f32; 2], 0_f32, 0_f32);
        for step in 0..steps {
            let before = bench.sim.wheel_poses();
            let car = bench.rotation();
            bench.sim.step(input);
            let turn = car * bench.rotation().inverse();
            let speed = bench.own_velocity().x;
            back = back.min(speed);
            sliding = sliding.max(bench.sim.drive_status().tyre_slide_speed);
            for (axle, wheel) in [0, 2].into_iter().enumerate() {
                let after = bench.sim.wheel_poses()[wheel].rotation;
                let turned = before[wheel].rotation.inverse() * (turn * after);
                let turned = -2.0 * turned.z.atan2(turned.w);
                let turned = (turned + PI).rem_euclid(2.0 * PI) - PI;
                let faster = turned * WHEEL_RADIUS / DT - speed;
                least[axle] = least[axle].min(faster);
                most[axle] = most[axle].max(faster);
                if axle == 1 && step % 6 == 0 && step < 60 {
                    course.push(format!("{faster:.2}"));
                }
            }
        }
        println!(
            "{name}: front {:.2}..{:.2}, rear {:.2}..{:.2}, rear each 0.1 s {course:?}, reported sliding {sliding:.2}, lowest car speed {back:.3}, at the end {:.2}",
            least[0],
            most[0],
            least[1],
            most[1],
            bench.own_velocity().x,
        );
    }
}

fn rest(bench: &mut Bench, car_type: CarType) {
    println!("\n## at rest {car_type:?}");
    bench.load_settled(car_type, 60.0, &[]);
    bench.run(IDLE, 240);
    let start = bench.position();
    let (mut fastest, mut turning, mut away) = (0_f32, 0_f32, 0_f32);
    for _ in 0..600 {
        bench.sim.step(IDLE);
        fastest = fastest.max(bench.speed());
        turning = turning.max(bench.turning().length());
        away = away.max(bench.position().distance(start));
    }
    println!(
        "flat 10 s: moved {:.4} m, at most {away:.5} m away, max |v| {fastest:.4} and turning {turning:.5} rad/s, y {:.4}",
        bench.position().distance(start),
        bench.position().y
    );
    for degrees in [3.0, 8.0, 15.0] {
        let plank = slope(40.0, degrees, Quat::IDENTITY);
        let on_top = Pose {
            position: plank.1.position + plank.1.rotation * Vec3::Y * (CAR_REST_HEIGHT + 0.03),
            ..plank.1
        };
        bench.load_one(car_type, on_top, &[plank]);
        bench.run(HANDBRAKE, 60);
        let start = bench.position();
        let mut last = start;
        let mut creep = Vec::new();
        for _ in 0..5 {
            bench.run(HANDBRAKE, 60);
            creep.push(format!("{:.2}", bench.position().distance(last) * 1000.0));
            last = bench.position();
        }
        println!(
            "{degrees} deg slope, handbrake, 5 s: slid {:.3} m, in each second (mm) {creep:?}",
            last.distance(start)
        );
    }
}

fn bumps(bench: &mut Bench) {
    println!("\n## 6 cm plank step (5 m long) Sedan");
    for kmh in [20.0, 50.0, 80.0] {
        let plank = (ObstacleKind::Ramp, at(35.0, 0.03, 0.0, Quat::IDENTITY));
        bench.load_settled(CarType::Sedan, 60.0, &[plank]);
        bench.launch_forward(kmh);
        let (mut lowest, mut highest, mut load) = (0_f32, 0_f32, 0_f32);
        let (mut jump, mut loss, mut impact) = (0_f32, 0_f32, 0_f32);
        while bench.position().x > 25.0 {
            let (rise, speed) = (bench.velocity().y, bench.speed());
            let hub = bench.sim.hub_poses()[0].position.y;
            bench.sim.step(CarInput {
                throttle: speed < kmh / 3.6,
                ..IDLE
            });
            load = load.max(((bench.velocity().y - rise) / DT).abs());
            lowest = lowest.min(bench.pitch());
            highest = highest.max(bench.pitch());
            jump = jump.max((bench.sim.hub_poses()[0].position.y - hub).abs());
            loss = loss.max(speed - bench.speed());
            impact = impact.max(bench.impact());
        }
        println!(
            "{kmh} km/h: peak vertical {:.2} g, pitch {lowest:.2}..{highest:.2} deg, largest wheel jump in one step {jump:.3} m, body impact {impact:.2}, biggest one-step speed loss {loss:.2} m/s",
            load / GRAVITY
        );
    }
}

fn drops(bench: &mut Bench, car_type: CarType) {
    println!("\n## drops on the wheels {car_type:?}");
    for height in [0.1, 0.3, 0.6, 1.0, 1.5, 2.0] {
        let mut start = standing(40.0, 0.0, heading_west());
        start.position.y += height;
        bench.load_one(car_type, start, &[]);
        let mut heights = Vec::new();
        let (mut up, mut load, mut impact) = (0_f32, 0_f32, 0_f32);
        let mut depth = Depth::default();
        let (mut landed, mut in_air) = (false, 0);
        let (mut lowest, mut load_at_lowest) = (f32::MAX, 0.0);
        for _ in 0..360 {
            let before = bench.velocity().y;
            bench.sim.step(IDLE);
            let push = (bench.velocity().y - before) / DT;
            load = load.max(push);
            up = up.max(bench.velocity().y);
            impact = impact.max(bench.impact());
            depth.add(bench);
            let y = bench.position().y;
            heights.push(y);
            if bench.sim.drive_status().wheels_on_ground == 4 {
                landed = true;
                if y < lowest {
                    (lowest, load_at_lowest) = (y, push);
                }
            } else if landed {
                in_air += 1;
            }
        }
        let lowest = smallest(heights.iter().copied());
        let turn = heights.iter().position(|&y| y == lowest).unwrap_or(0);
        let rebound = largest(heights[turn..].iter().copied()) - CAR_REST_HEIGHT;
        let settled = heights
            .iter()
            .rposition(|y| (y - CAR_REST_HEIGHT).abs() > 0.01)
            .unwrap_or(0);
        println!(
            "{height} m: {}, lowest {lowest:.3} (travel from rest {:.3}), rebound +{rebound:.3} m, up speed {up:.2}, peak acc {:.2} g, at the lowest point {:.2} g, settled(1cm) {:.2} s, body hit ground at {impact:.2} m/s, steps with a wheel in the air after landing {in_air}, dent {:.3}",
            depth.text(),
            CAR_REST_HEIGHT - lowest,
            load / GRAVITY,
            load_at_lowest / GRAVITY,
            seconds(settled),
            bench.deepest_dent(),
        );
    }
}

fn ramp(bench: &mut Bench) {
    println!("\n## ramp jump Sedan");
    for kmh in [40.0, 60.0, 80.0] {
        bench.load_settled(CarType::Sedan, 70.0, &[slope(55.0, 15.0, heading_west())]);
        bench.launch_forward(kmh);
        let (mut top, mut impact, mut loss) = (0_f32, 0_f32, 0_f32);
        let (mut lowest, mut highest) = (0_f32, 0_f32);
        let mut depth = Depth::default();
        let (mut in_air, mut up, mut load) = (0, 0_f32, 0_f32);
        let mut flights = Vec::new();
        for _ in 0..300 {
            let before = bench.velocity();
            bench.sim.step(IDLE);
            loss = loss.max(before.length() - bench.speed());
            top = top.max(bench.position().y);
            lowest = lowest.min(bench.pitch());
            highest = highest.max(bench.pitch());
            impact = impact.max(bench.impact());
            if bench.sim.drive_status().wheels_on_ground == 0 {
                in_air += 1;
            } else if in_air > 0 {
                flights.push(format!("{:.2}", seconds(in_air)));
                in_air = 0;
            }
            if !flights.is_empty() {
                up = up.max(bench.velocity().y);
                load = load.max((bench.velocity().y - before.y) / DT);
            }
            // Past the ramp, where the ground is flat again.
            if bench.position().x < 50.0 {
                depth.add(bench);
            }
        }
        println!(
            "{kmh}: {}, up speed {up:.2} and peak {:.2} g after landing, top {top:.2} m, flights {flights:?} s, pitch {lowest:.0}..{highest:.0}, body hit {impact:.1} m/s, up.y {:.2}, end v {:.1}, power {:.2}, largest one-step loss {loss:.1}",
            depth.text(),
            load / GRAVITY,
            bench.upright(),
            bench.speed() * 3.6,
            bench.sim.engine_power(),
        );
    }
}

fn walls(bench: &mut Bench) {
    println!("\n## wall, straight Sedan");
    for kmh in [10.0, 15.0, 20.0, 30.0, 50.0, 80.0, 120.0] {
        // Far enough away for a few steps before the hit.
        bench.load_settled(CarType::Sedan, 6.0 + kmh * 0.05, &wall());
        bench.launch_forward(kmh);
        let start = bench.velocity().x.abs();
        let mut speeds = vec![bench.velocity().x];
        for _ in 0..240 {
            bench.sim.step(IDLE);
            speeds.push(bench.velocity().x);
        }
        let rebound = largest(speeds.iter().copied());
        let changes = || speeds.windows(2).map(|pair| pair[1] - pair[0]);
        let peak = largest(changes()) / DT;
        let hit = changes()
            .position(|change| change > 0.1 * start)
            .unwrap_or(0);
        let stopped = speeds.iter().position(|&v| v > -0.05 * start).unwrap_or(0);
        let steps = stopped.saturating_sub(hit);
        println!(
            "{kmh:>5} km/h: rebound {rebound:.2} m/s (e {:.2}), stop in {steps} steps ({:.0} ms), peak {:.0} g, dent {:.3}, end x {:.2}, speeds {:.1?}",
            rebound / start,
            seconds(steps) * 1000.0,
            peak / GRAVITY,
            bench.deepest_dent(),
            bench.position().x,
            &speeds[hit..(stopped + 2).min(speeds.len())],
        );
    }
}

fn taps(bench: &mut Bench) {
    println!("\n## taps on the wall: start 0.1 m away");
    for car_type in CarType::ALL {
        for kmh in [3.0, 5.0, 8.0, 12.0, 20.0, 40.0, 56.0, 64.0] {
            bench.load_settled(car_type, 2.45, &wall());
            bench.launch_forward(kmh);
            let start = bench.velocity().x.abs();
            let (mut rebound, mut peak, mut steps) = (0_f32, 0_f32, 0);
            let (mut lowest, mut highest, mut top) = (0_f32, 0_f32, 0_f32);
            for _ in 0..120 {
                let before = bench.velocity().x;
                bench.sim.step(IDLE);
                let push = (bench.velocity().x - before) / DT;
                peak = peak.max(push);
                steps += u32::from(push > 0.05 * start / DT);
                rebound = rebound.max(bench.velocity().x);
                lowest = lowest.min(bench.pitch());
                highest = highest.max(bench.pitch());
                top = top.max(bench.position().y);
            }
            println!(
                "{car_type:?} {kmh} km/h: rebound {rebound:.3} m/s (e {:.3}), {steps} steps, peak {:.0} g, pitch {lowest:.2}..{highest:.2}, centre up {:.3}",
                rebound / start,
                peak / GRAVITY,
                top - CAR_REST_HEIGHT,
            );
        }
    }
}

fn glance(bench: &mut Bench) {
    println!("\n## glancing wall hits, 60 km/h, angle between the path and the wall");
    for degrees in [20.0_f32, 30.0, 45.0] {
        let rotation = heading_west() * Quat::from_rotation_y((90.0 - degrees).to_radians());
        let path = rotation * Vec3::X;
        let along = path.z.signum();
        let start = standing(2.4, along * -4.0, rotation);
        let start = Pose {
            position: start.position - path * 3.0,
            ..start
        };
        bench.load_one(CarType::Sedan, start, &wall());
        bench.run(IDLE, 30);
        bench.launch_forward(60.0);
        let mut hit = None;
        let mut course = Vec::new();
        // Loss of speed into the wall and along it, from the first step with a clear loss.
        let mut losses: Vec<(f32, f32)> = Vec::new();
        for step in 0..150 {
            let before = bench.velocity();
            bench.sim.step(IDLE);
            let after = bench.velocity();
            let loss = (after.x - before.x, (before.z - after.z) * along);
            if (loss.0 > 0.3 || !losses.is_empty()) && losses.len() < 8 {
                losses.push(loss);
            }
            let touches =
                |event: &SimEvent| matches!(event, SimEvent::Impact { ground: false, .. });
            if hit.is_none() && bench.sim.step_events().iter().any(touches) {
                hit = Some(step);
            }
            let since = hit.map(|hit| step - hit);
            if since.is_some_and(|since| since % 5 == 0 && since <= 50) {
                course.push(format!(
                    "{:.1}/{:.1}/{:.0}",
                    after.z * along,
                    after.x,
                    path.angle_between(bench.forward()).to_degrees()
                ));
            }
        }
        let angle = degrees.to_radians();
        println!(
            "{degrees} deg, before: along {:.1} into {:.1}; along/away/yaw deg each 5 steps from contact {course:?}, end z {:.1} x {:.1}",
            60.0 / 3.6 * angle.cos(),
            60.0 / 3.6 * angle.sin(),
            bench.position().z * along,
            bench.position().x,
        );
        let sum = losses
            .iter()
            .fold((0.0, 0.0), |s, l| (s.0 + l.0, s.1 + l.1));
        let losses: Vec<_> = losses
            .iter()
            .map(|(into, along)| format!("{into:.2}/{along:.2}"))
            .collect();
        println!(
            "   lost into/along the wall in the first {} steps {losses:?}, sum {:.2}/{:.2}, ratio {:.2} (friction coefficient is 0.6)",
            losses.len(),
            sum.0,
            sum.1,
            sum.1 / sum.0,
        );
    }
}

fn pillar(bench: &mut Bench) {
    println!("\n## thin pillar 50 km/h, off centre by this much (m)");
    for offset in [0.0, 0.4, 0.5, 0.7, 0.9] {
        let pillar = (
            ObstacleKind::ThinPillar,
            at(0.0, 2.0, offset, Quat::IDENTITY),
        );
        bench.load_settled(CarType::Sedan, 6.0, &[pillar]);
        bench.launch_forward(50.0);
        let (mut turned, mut most, mut fastest) = (0.0, 0.0_f32, 0.0_f32);
        let mut turning = 0;
        for _ in 0..240 {
            bench.sim.step(IDLE);
            let rate = bench.turning().y;
            turned += rate * DT;
            most = most.max(turned.abs());
            if rate.abs() > fastest.abs() {
                fastest = rate;
            }
            turning += u32::from(rate.abs() > 0.3);
        }
        println!(
            "offset {offset}: max yaw rate {fastest:.2} rad/s, most turned {:.0} deg, end {:.0}, steps with yaw > 0.3: {turning}, end x {:.2}",
            most.to_degrees(),
            turned.to_degrees(),
            bench.position().x,
        );
    }
}

fn spin(bench: &mut Bench) {
    println!("\n## yaw spin given to a rolling car, wheels free");
    for kmh in [0.0, 30.0, 60.0] {
        for rate in [2.0, 4.0] {
            bench.load_settled(CarType::Sedan, 60.0, &[]);
            let velocity = bench.forward() * kmh / 3.6;
            bench
                .sim
                .launch_spinning(velocity, Vec3::new(0.0, rate, 0.0));
            let (mut turned, mut over) = (0.0, None);
            for step in 1..=240 {
                bench.sim.step(IDLE);
                turned += bench.turning().y * DT;
                if bench.turning().y < rate * 0.1 {
                    over.get_or_insert(seconds(step));
                }
            }
            println!(
                "{kmh} km/h, {rate} rad/s: turned {:.0} deg, 10 % left after {over:?} s",
                turned.to_degrees()
            );
        }
    }
}

fn slides(bench: &mut Bench) {
    println!("\n## roof / side slides and rollovers Sedan");
    for (name, roll, y) in [("roof", PI, 0.95), ("side", FRAC_PI_2, 1.05)] {
        let lying = at(60.0, y, 0.0, heading_west() * Quat::from_rotation_x(roll));
        bench.load_one(CarType::Sedan, lying, &[]);
        bench.run(IDLE, 120);
        let upright = bench.upright();
        bench.sim.launch(Vec3::new(-50.0 / 3.6, 0.0, 0.0));
        let start = bench.position();
        let mut steps = 0;
        while bench.speed() > 0.3 && steps < 900 {
            bench.sim.step(IDLE);
            steps += 1;
        }
        println!(
            "{name}: up.y before {upright:.2}, 50 km/h slide {:.1} m in {:.2} s, mean {:.2} m/s2, up.y after {:.2}, w {:.3}",
            bench.position().distance(start),
            seconds(steps),
            50.0 / 3.6 / seconds(steps),
            bench.upright(),
            bench.turning().length(),
        );
    }
    for rate in [200.0_f32, 400.0] {
        let across = heading_west() * Quat::from_rotation_y(FRAC_PI_2);
        bench.load_one(CarType::Sedan, at(80.0, 1.6, 0.0, across), &[]);
        bench.sim.launch_spinning(
            Vec3::new(-70.0 / 3.6, 0.0, 0.0),
            Vec3::new(-rate.to_radians(), 0.0, 0.0),
        );
        let start = bench.position();
        let (mut steps, mut still) = (0, 0);
        let (mut turned, mut top) = (0.0, 0_f32);
        while still < 30 && steps < 900 {
            bench.sim.step(IDLE);
            steps += 1;
            turned += bench.turning().dot(bench.forward()) * DT;
            top = top.max(bench.position().y);
            let slow = bench.speed() < 0.2 && bench.turning().length() < 0.2;
            still = if slow { still + 1 } else { 0 };
        }
        println!(
            "sideways 70 km/h, roll {rate} deg/s from 1.6 m: {:.1} turns, {:.1} m, {:.1} s, top {top:.2} m, up.y {:.2}",
            turned / (2.0 * PI),
            bench.position().distance(start),
            seconds(steps),
            bench.upright(),
        );
    }
}

/// What a part did since it came off.
struct Flight {
    off: usize,
    /// The last step in which it moved or turned.
    moving: usize,
    from: Vec3,
    pose: Pose,
    highest: f32,
    fastest: f32,
    turned: f32,
    /// Steps with its centre inside the cabin or the engine bay.
    inside: u32,
}

fn parts(bench: &mut Bench) {
    println!("\n## parts that came off Sedan");
    for kmh in [80.0, 100.0, 120.0, 150.0] {
        bench.load_settled(CarType::Sedan, 12.0, &wall());
        bench.launch_forward(kmh);
        follow_parts(bench, &format!("{kmh} front"));
    }
    let across = standing(5.0, 0.0, Quat::from_rotation_y(FRAC_PI_2));
    let pillar = (ObstacleKind::ThinPillar, at(0.0, 2.0, -0.5, Quat::IDENTITY));
    bench.load_one(CarType::Sedan, across, &[pillar]);
    bench.run(IDLE, 30);
    bench.sim.launch(Vec3::new(-60.0 / 3.6, 0.0, 0.0));
    follow_parts(bench, "60 side");
}

fn follow_parts(bench: &mut Bench, name: &str) {
    let mut flights: Vec<Option<Flight>> = Vec::new();
    flights.resize_with(bench.sim.detachable_parts().len(), || None);
    for step in 0..600 {
        bench.sim.step(IDLE);
        let car = bench.sim.car_pose();
        for (part, flight) in bench.sim.detachable_parts().iter().zip(&mut flights) {
            if part.state() != PartState::Off {
                continue;
            }
            let Some(pose) = bench.sim.part_pose(part) else {
                continue;
            };
            let flight = flight.get_or_insert(Flight {
                off: step,
                moving: step,
                from: pose.position,
                pose,
                highest: pose.position.y,
                fastest: 0.0,
                turned: 0.0,
                inside: 0,
            });
            let moved = pose.position.distance(flight.pose.position);
            let turned = flight.pose.rotation.angle_between(pose.rotation);
            if moved > 0.0007 || turned > 0.003 {
                flight.moving = step;
            }
            flight.highest = flight.highest.max(pose.position.y);
            flight.fastest = flight.fastest.max(moved / DT);
            // The angle between equal rotations is not quite 0.
            if step > flight.off {
                flight.turned += turned;
            }
            flight.pose = pose;
            let local = car.rotation.inverse() * (pose.position - car.position);
            let inside = (-2.0..1.3).contains(&local.x)
                && (-0.35..0.4).contains(&local.y)
                && local.z.abs() < 0.75;
            flight.inside += u32::from(inside);
        }
    }
    let car = bench.position();
    let mut attached = 0;
    for (part, flight) in bench.sim.detachable_parts().iter().zip(&flights) {
        match flight {
            Some(flight) => println!(
                "{name} {:?}: off at {:.2}s, moved {:.2} m, top speed {:.1}, highest {:.2} m, turned {:.0} deg, still after {:.2} s, rests {:.2} m from the car centre, y {:.2}, centre inside the car for {} steps",
                part.kind(),
                seconds(flight.off),
                flight.from.distance(flight.pose.position),
                flight.fastest,
                flight.highest,
                flight.turned.to_degrees(),
                seconds(flight.moving - flight.off),
                flight.pose.position.distance(car),
                flight.pose.position.y,
                flight.inside,
            ),
            None if part.state() == PartState::Attached => attached += 1,
            None => println!("{name} {:?}: {:?}", part.kind(), part.state()),
        }
    }
    let pieces = bench.sim.debris().pieces();
    let mut distances: Vec<f32> = pieces.iter().map(|p| p.position.distance(car)).collect();
    distances.sort_by(f32::total_cmp);
    println!(
        "{name}: {attached} parts attached; debris {} pieces, resting {}, median {:.1} m from the car, farthest {:.1}",
        pieces.len(),
        pieces.iter().filter(|piece| piece.resting).count(),
        distances.get(distances.len() / 2).unwrap_or(&0.0),
        distances.last().unwrap_or(&0.0),
    );
}

fn debris(bench: &mut Bench) {
    println!("\n## debris settle time (120 km/h wall)");
    bench.load_settled(CarType::Sedan, 12.0, &wall());
    bench.launch_forward(120.0);
    for step in 0..300 {
        bench.sim.step(IDLE);
        if step % 20 != 0 {
            continue;
        }
        let pieces = bench.sim.debris().pieces();
        let speeds = pieces.iter().map(|piece| piece.velocity.length());
        println!(
            "t {:.2}: {} pieces, resting {}, fastest {:.1}",
            seconds(step),
            pieces.len(),
            pieces.iter().filter(|piece| piece.resting).count(),
            speeds.fold(0.0, f32::max)
        );
    }
}

fn cars(bench: &mut Bench) {
    println!("\n## a sedan hits a standing crossover at 50 km/h");
    for (name, heading) in [
        ("t-bone", Quat::from_rotation_y(FRAC_PI_2)),
        ("rear-end", heading_west()),
    ] {
        let struck = standing(0.0, 0.0, heading);
        let striker = standing(12.0, 0.0, heading_west());
        bench.load(
            &[(CarType::Sedan, striker), (CarType::Crossover, struck)],
            &[],
        );
        bench.run(IDLE, 60);
        bench.launch_forward(50.0);
        let mut fastest = 0_f32;
        for _ in 0..240 {
            bench.sim.step(IDLE);
            for car in bench.sim.cars().skip(1) {
                fastest = fastest.max(car.velocity().0.length());
            }
        }
        for car in bench.sim.cars().skip(1) {
            println!(
                "{name}: struck car reached {fastest:.2} m/s, moved {:.2} m, its up.y {:.2}; striker v end {:.2}, moved to x {:.2}",
                car.pose().position.distance(struck.position),
                (car.pose().rotation * Vec3::Y).y,
                bench.speed(),
                bench.position().x,
            );
        }
    }
}

/// The fastest of many equal rounds, which other programs disturb least.
fn cost(bench: &mut Bench) {
    println!("\n## mean time of a step, fastest of 200 rounds");
    for (name, height, steps) in [("driving off", 0.0, 120), ("landing from 1.5 m", 1.5, 60)] {
        let mut best = f64::MAX;
        for _ in 0..200 {
            let mut start = standing(40.0, 0.0, heading_west());
            start.position.y += height;
            bench.load_one(CarType::Sedan, start, &[]);
            let clock = Instant::now();
            bench.run(THROTTLE, steps);
            best = best.min(clock.elapsed().as_secs_f64());
        }
        println!(
            "{name}, {steps} steps: {:.1} us per step",
            best * 1e6 / f64::from(steps)
        );
    }
}
