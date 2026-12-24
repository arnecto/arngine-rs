//! The acceptance of the engine's scene with the cars (`docs/PLAN_SCENE.md`, G2): a game moves
//! a wall while two cars drive among obstacles and zones. It does the same every time, and on
//! the level as the editor saves it.

use std::path::{Path, PathBuf};

use cars::game::{CarCommands, CarInput, CarQueries, Cars};
use engine::{
    Error, Event, Game, Headless, ObjectId, PlayerId, Pose, Program, Quat, Setup, Tick, Vec3,
};

/// Longer than the sedan takes to the gate and the wall through the lane.
const STEPS: u32 = 180;

/// Holds the pedal of the driven car and, in a level with a second wall, pushes that wall
/// along x. "again" restarts the level and "next" goes on to the yard.
#[derive(Default)]
struct Yard {
    level: String,
    starts: u32,
    wall: Option<ObjectId>,
    gate: Option<ObjectId>,
    lane: Option<ObjectId>,
    #[cfg(feature = "editor")]
    /// Only a yard that was edited has a second pillar.
    second_pillar: Option<ObjectId>,
    steps: u16,
    /// Cars that entered the gate.
    cars_in: u32,
    /// How often the wall entered and left the lane.
    wall_in: u32,
    wall_out: u32,
}

impl Game for Yard {
    fn load(&mut self, cx: &mut Setup) -> Result<(), Error> {
        cx.level(&self.level)
    }

    fn start(&mut self, cx: &mut Tick) {
        *self = Self {
            level: std::mem::take(&mut self.level),
            starts: self.starts + 1,
            wall: cx.object("wall 2"),
            gate: cx.zone("gate"),
            lane: cx.zone("lane"),
            #[cfg(feature = "editor")]
            second_pillar: cx.object("pillar 2"),
            ..Self::default()
        };
    }

    fn event(&mut self, cx: &mut Tick, event: Event) {
        match event {
            Event::ZoneEntered { zone, object } if Some(zone) == self.gate => {
                assert!(cx.cars().contains(&object));
                self.cars_in += 1;
            }
            Event::ZoneEntered { zone, object } if Some(zone) == self.lane => {
                assert_eq!(Some(object), self.wall);
                self.wall_in += 1;
            }
            Event::ZoneLeft { zone, .. } if Some(zone) == self.lane => self.wall_out += 1,
            _ => {}
        }
    }

    fn tick(&mut self, cx: &mut Tick) {
        if cx.pressed(PlayerId::FIRST, "again") {
            cx.restart_level();
        }
        if cx.pressed(PlayerId::FIRST, "next") {
            cx.change_level("yard").expect("it is there");
        }
        if let Some(car) = cx.driven_car() {
            let input = CarInput {
                throttle: true,
                ..CarInput::default()
            };
            assert!(cx.drive(car, input));
        }
        if let Some(wall) = self.wall {
            self.steps += 1;
            let pose = Pose {
                position: Vec3::new(f32::from(self.steps) * 0.15, 1.5, 20.0),
                rotation: Quat::IDENTITY,
            };
            assert!(cx.place(wall, pose));
        }
    }
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn levels() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/levels")
}

fn game_in(levels: PathBuf, level: &str) -> Headless<Yard> {
    let game = Yard {
        level: level.to_string(),
        ..Yard::default()
    };
    Program::new("Yard")
        .module(Cars::new())
        .assets(root().join("assets"))
        .levels(levels)
        .action("again", &[])
        .action("next", &[])
        .headless(game)
        .expect("it loads")
}

fn game(level: &str) -> Headless<Yard> {
    game_in(levels(), level)
}

/// The hashes of a try, step by step.
fn a_try(game: &mut Headless<Yard>) -> Vec<u64> {
    (0..STEPS)
        .map(|_| {
            game.steps(1);
            game.state_hash()
        })
        .collect()
}

fn press(game: &mut Headless<Yard>, action: &str) {
    assert!(game.hold(PlayerId::FIRST, action, true));
    game.steps(1);
    game.hold(PlayerId::FIRST, action, false);
}

/// What the zones told the game.
fn told(game: &Headless<Yard>) -> (u32, u32, u32) {
    let game = game.game();
    (game.cars_in, game.wall_in, game.wall_out)
}

#[test]
fn a_wall_moved_among_driving_cars_is_the_same_twice() {
    let mut first = game("yard");
    let hashes = a_try(&mut first);
    assert_eq!(told(&first), (1, 1, 1));
    let mut second = game("yard");
    assert_eq!(a_try(&mut second), hashes);
    assert_eq!(told(&second), told(&first));
}

#[test]
fn a_restart_of_the_yard_runs_like_a_fresh_load() {
    let fresh = a_try(&mut game("yard"));
    let mut again = game("yard");
    a_try(&mut again);
    press(&mut again, "again");
    assert_eq!(again.game().starts, 2);
    assert_eq!(a_try(&mut again), fresh);
    assert_eq!(told(&again), (1, 1, 1));
}

#[test]
fn a_change_to_the_yard_runs_like_a_fresh_load() {
    let fresh = a_try(&mut game("yard"));
    let mut changed = game("one-wall");
    assert_ne!(a_try(&mut changed), fresh);
    press(&mut changed, "next");
    assert_eq!(changed.game().starts, 2);
    assert_eq!(a_try(&mut changed), fresh);
    assert_eq!(told(&changed), (1, 1, 1));
}

/// The level saved by the editor of the scene runs as the file it was loaded from, and what
/// was added in the editor is there when it is loaded again.
#[cfg(feature = "editor")]
#[test]
fn the_yard_saved_in_the_editor_runs_the_same() {
    use engine::module::editor::{Editor, Spawn};
    use engine::module::level::{files::LevelFiles, load_file};
    use engine::module::scene::Scene;

    let dir = std::env::temp_dir().join(format!("arngine-yard-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");

    let cars = Cars::new().module(Some(root().join("assets")));
    let mut scene = Scene::with_modules(vec![Box::new(cars)]).expect("the catalogs join");
    let level = load_file(&levels().join("yard.json"), scene.catalog()).expect("it loads");
    scene.load(&level);
    let path = dir.join("yard.json");
    let mut files = LevelFiles::new(Some(dir.clone()), Some(&path), &scene, level.sun);
    files.save(&scene, level.sun);
    assert!(path.is_file(), "{:?}", files.message());
    let saved = a_try(&mut game_in(dir.clone(), "yard"));
    assert_eq!(saved, a_try(&mut game("yard")));

    let mut editor = Editor::default();
    editor.toggle();
    let mut additions = scene.catalog().additions.iter();
    let pillar = additions.position(|entry| entry.label == "Pillar");
    let spawn = Spawn {
        at: Vec3::new(-20.0, 0.0, 8.0),
        facing: Vec3::X,
    };
    editor.add(&mut scene, pillar.expect("an entry"), spawn);
    files.save(&scene, level.sun);
    assert!(game("yard").game().second_pillar.is_none());
    assert!(game_in(dir.clone(), "yard").game().second_pillar.is_some());
    let _ = std::fs::remove_dir_all(&dir);
}
