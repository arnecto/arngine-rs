//! What a game emits and hears of effects. None of it may change a run.

use std::path::PathBuf;

use glam::Vec3;

use crate::base::Pose;
use crate::level::{self, Level};
use crate::model_object::MOTION;
use crate::object::{ModelRef, Value};
use crate::scene::Scene;
use crate::{Effect, Emission, Emitter, Error, Event, Game, ObjectId, Program, Setup, Tick};

/// A folder with the level `fall`: a movable crate 3 m over the ground.
struct Levels(PathBuf);

impl Levels {
    fn new(name: &str) -> Self {
        let folder =
            std::env::temp_dir().join(format!("arngine-game-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("a folder for a test");
        let mut scene = Scene::new();
        let model = ModelRef {
            path: "models/crate.glb".into(),
            bounds: [Vec3::splat(-0.5), Vec3::splat(0.5)],
            animation: None,
        };
        let id = scene.add_model(model, Vec3::ZERO).expect("there is room");
        scene.set_value(id, MOTION, Value::Choice(1));
        let resting = scene.pose(id).expect("placed");
        scene.place(
            id,
            Pose {
                position: Vec3::Y * 3.0,
                ..resting
            },
        );
        let level = Level {
            objects: scene.capture(),
            ..Level::default()
        };
        level::save_file(&folder.join("fall.json"), &level, scene.catalog()).expect("saved");
        Self(folder)
    }
}

impl Drop for Levels {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Default)]
struct Sparkler {
    /// Whether it emits.
    emits: bool,
    crate_id: Option<ObjectId>,
    impacts: Vec<(ObjectId, Option<ObjectId>, Vec3, f32)>,
}

impl Game for Sparkler {
    fn load(&mut self, cx: &mut Setup) -> Result<(), Error> {
        cx.add_effect(
            "mine",
            Effect {
                count: 5,
                ..Effect::SHARDS
            },
        )?;
        assert!(cx.add_effect("dust", Effect::DUST).is_err());
        cx.level("fall")
    }

    fn start(&mut self, cx: &mut Tick) {
        self.crate_id = cx.object("model 1");
        if self.emits {
            let emitter = Emitter {
                on: self.crate_id,
                ..Emitter::at(Vec3::Y, 120.0)
            };
            cx.start_emitter("mine", emitter).expect("there is room");
        }
    }

    fn event(&mut self, _cx: &mut Tick, event: Event) {
        if let Event::Impact {
            object,
            other,
            position,
            speed,
        } = event
        {
            self.impacts.push((object, other, position, speed));
        }
    }

    fn tick(&mut self, cx: &mut Tick) {
        if self.emits {
            cx.emit("mine", Emission::at(Vec3::Y)).expect("it is there");
            cx.emit_effect(&Effect::SPARKS, Emission::at(Vec3::Y))
                .expect("good");
            assert!(cx.emit("no such", Emission::at(Vec3::Y)).is_err());
        }
    }
}

/// The hashes step by step, the impacts heard and the most particles that lived.
fn run(levels: &Levels, emits: bool, effects: bool) -> (Vec<u64>, Sparkler, usize) {
    let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let program = Program::new("Sparkler")
        .assets(assets)
        .levels(&levels.0)
        .effects(effects);
    let game = Sparkler {
        emits,
        ..Sparkler::default()
    };
    let mut game = program.headless(game).expect("it loads");
    let mut most = 0;
    let hashes = (0..150)
        .map(|_| {
            game.steps(1);
            most = most.max(game.run.app.effects().particles.alive().count());
            game.state_hash()
        })
        .collect();
    (hashes, std::mem::take(&mut game.run.game), most)
}

#[test]
fn a_game_hears_of_impacts_and_what_it_emits_changes_no_run() {
    let levels = Levels::new("effects");
    let (hashes, quiet, built_in) = run(&levels, false, true);
    let (emitted_hashes, emitted, most) = run(&levels, true, true);
    let (off_hashes, off, none) = run(&levels, true, false);
    assert_eq!(emitted_hashes, hashes);
    assert_eq!(off_hashes, hashes);
    assert!(built_in > 0 && most > built_in + 100, "{built_in} {most}");
    assert_eq!(none, 0);
    // The crate lands: heard whatever is switched on.
    let (object, other, position, speed) = quiet.impacts[0];
    assert_eq!((Some(object), other), (quiet.crate_id, None));
    assert!(position.y.abs() < 0.2, "{position}");
    assert!(speed > 4.0 && speed < 9.0, "{speed}");
    assert_eq!(emitted.impacts.len(), quiet.impacts.len());
    assert_eq!(off.impacts.len(), quiet.impacts.len());
}
