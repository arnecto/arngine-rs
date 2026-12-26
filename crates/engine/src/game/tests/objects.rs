//! The game API for objects, on the engine's own scene with a level of a wall and two crates.

use std::path::{Path, PathBuf};

use glam::{Quat, Vec3};

use crate::base::Pose;
use crate::level::{self, Level, LevelObject};
use crate::model_collider::ColliderKind;
use crate::model_object;
use crate::object::{ModelRef, Value};
use crate::world::ObjectId;
use crate::{Error, Event, Game, Headless, ModelSpawn, PlayerId, Program, Setup, Tick};

const CRATE: &str = "models/crate.glb";

/// Writes a level with a wall, a movable crate on the ground at x = 0, a still crate at
/// x = 6 and a zone at x = -6; returns its folder.
pub(super) fn folder() -> PathBuf {
    static FOLDER: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    let make = || {
        let folder =
            std::env::temp_dir().join(format!("arngine-game-objects-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("made");
        let pose = |x, y| Pose {
            position: Vec3::new(x, y, 0.0),
            rotation: Quat::IDENTITY,
        };
        let catalog = &model_object::CATALOG;
        let model = |number, x, motion| {
            let values = vec![
                (model_object::SCALE, Value::Integer(100)),
                (model_object::COLLIDER, Value::Choice(0)),
                (model_object::MOTION, Value::Choice(motion)),
            ];
            let bounds = [Vec3::splat(-0.5), Vec3::splat(0.5)];
            let path = CRATE.into();
            LevelObject {
                kind: catalog.kind(model_object::KIND_NAME).expect("a kind"),
                number,
                pose: pose(x, 0.5),
                values: crate::object::Values::new(values).with_model(Some(ModelRef {
                    path,
                    bounds,
                    animation: None,
                })),
            }
        };
        let kind = catalog.kind("wall").expect("a kind");
        let wall = LevelObject {
            kind,
            number: 1,
            pose: Pose {
                position: Vec3::new(0.0, 1.5, 20.0),
                rotation: Quat::IDENTITY,
            },
            values: crate::object::Values::default(),
        };
        let zone = crate::zone::Zone {
            name: "pit".to_string(),
            pose: pose(-6.0, 1.0),
            shape: crate::zone::ZoneShape::Box {
                half_extents: Vec3::ONE,
            },
        };
        let level = Level {
            objects: vec![wall, model(1, 0.0, 1), model(2, 6.0, 0)],
            zones: vec![zone],
            ..Level::default()
        };
        let path = level::path_in(&folder, "objects");
        level::save_file(&path, &level, catalog).expect("saved");
        folder
    };
    FOLDER.get_or_init(make).clone()
}

/// Does what `run` says in each step, the first of a try being 0.
struct Script {
    run: fn(&mut Tick, u32),
    step: u32,
    events: Vec<(u32, Event)>,
}

impl Game for Script {
    fn load(&mut self, cx: &mut Setup) -> Result<(), Error> {
        cx.level("objects")
    }

    fn start(&mut self, _cx: &mut Tick) {
        self.step = 0;
        self.events.clear();
    }

    fn event(&mut self, _cx: &mut Tick, event: Event) {
        self.events.push((self.step, event));
    }

    fn tick(&mut self, cx: &mut Tick) {
        if cx.pressed(PlayerId::FIRST, "again") {
            cx.restart_level();
            return;
        }
        (self.run)(cx, self.step);
        self.step += 1;
    }
}

fn program() -> Program {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    Program::new("objects")
        .assets(assets)
        .levels(folder())
        .action("again", &["R"])
}

fn game(run: fn(&mut Tick, u32)) -> Headless<Script> {
    let script = Script {
        run,
        step: 0,
        events: Vec::new(),
    };
    program().headless(script).expect("it loads")
}

fn at(x: f32, y: f32, z: f32) -> Pose {
    Pose {
        position: Vec3::new(x, y, z),
        rotation: Quat::IDENTITY,
    }
}

fn movable(x: f32, y: f32, z: f32) -> ModelSpawn {
    ModelSpawn {
        movable: true,
        ..ModelSpawn::at(at(x, y, z))
    }
}

fn find(cx: &Tick, name: &str) -> ObjectId {
    cx.object(name).expect("it is there")
}

fn names(cx: &Tick) -> Vec<String> {
    cx.objects()
        .map(|id| cx.name(id).expect("listed"))
        .collect()
}

#[test]
fn objects_are_listed_found_spawned_and_removed() {
    let mut run = game(|cx, step| match step {
        0 => {
            assert_eq!(names(cx), ["wall 1", "model 1", "model 2"]);
            let [wall, loose, still] = ["wall 1", "model 1", "model 2"].map(|n| find(cx, n));
            assert_eq!(cx.kind(wall), Some("wall"));
            assert_eq!(cx.kind(loose), Some("model"));
            assert_eq!(cx.model_of(loose), Some(CRATE));
            assert_eq!(cx.model_of(wall), None);
            assert!(cx.is_movable(loose));
            assert!(!cx.is_movable(still) && !cx.is_movable(wall));
            assert!(cx.velocity(loose).is_some());
            assert_eq!((cx.velocity(still), cx.velocity(wall)), (None, None));

            let new = cx.spawn(CRATE, movable(3.0, 4.0, 0.0)).expect("spawned");
            assert_eq!(names(cx), ["wall 1", "model 1", "model 2", "model 3"]);
            assert_eq!(cx.object("model 3"), Some(new));
            assert_eq!(cx.pose(new), Some(at(3.0, 4.0, 0.0)));

            assert!(cx.remove(still) && cx.remove(wall));
            assert!(!cx.remove(still) && !cx.remove(ObjectId::GROUND));
            assert_eq!(names(cx), ["model 1", "model 3"]);
            assert_eq!(cx.object("wall 1"), None);
            assert_eq!(
                (cx.pose(wall), cx.name(wall), cx.kind(wall)),
                (None, None, None)
            );
            assert!(!cx.place(still, at(0.0, 5.0, 0.0)));
            assert!(cx.place(new, at(3.0, 5.0, 0.0)));
        }
        10 => {
            let new = find(cx, "model 3");
            let velocity = cx.velocity(new).expect("it moves");
            assert!(velocity.linear.y < -1.0, "{velocity:?}");
            assert!(cx.remove(new));
            assert_eq!(cx.velocity(new), None);
        }
        _ => {}
    });
    run.steps(20);
}

#[test]
fn a_still_model_that_is_not_solid_is_only_seen() {
    let mut run = game(|cx, step| {
        if step != 0 {
            return;
        }
        let new = cx.spawn(CRATE, ModelSpawn::at(at(-3.0, 0.5, 0.0)));
        let new = new.expect("spawned");
        let hit = |cx: &Tick| {
            let from = Vec3::new(-3.0, 0.5, 5.0);
            cx.ray(from, Vec3::NEG_Z, 10.0, None).and_then(|h| h.object)
        };
        assert_eq!(hit(cx), Some(new));
        assert!(cx.set_solid(new, false));
        assert_eq!(hit(cx), None);
        // Moving it does not make it solid again.
        assert!(cx.place(new, at(-3.0, 0.5, 0.0)));
        assert_eq!(hit(cx), None);
        assert!(cx.set_solid(new, true));
        assert_eq!(hit(cx), Some(new));
        let [wall, loose, still] = ["wall 1", "model 1", "model 2"].map(|n| find(cx, n));
        // Nothing of the level, and nothing that would fall.
        for other in [wall, loose, still, ObjectId::GROUND] {
            assert!(!cx.set_solid(other, false));
        }
        let fell = cx.spawn(CRATE, movable(3.0, 4.0, 0.0)).expect("spawned");
        assert!(!cx.set_solid(fell, false));
    });
    run.steps(2);
}

#[test]
fn what_cannot_be_spawned_or_pushed_is_refused() {
    let mut run = game(|cx, step| {
        if step != 0 {
            return;
        }
        let pose = at(0.0, 3.0, 0.0);
        for path in [
            "models/none.glb",
            "../Cargo.toml",
            "C:/a.glb",
            "",
            "models/crate.png",
        ] {
            assert!(cx.spawn(path, ModelSpawn::at(pose)).is_err(), "{path}");
        }
        for scale in [0.0, 11.0, f32::NAN] {
            let spawn = ModelSpawn {
                scale,
                ..ModelSpawn::at(pose)
            };
            assert!(cx.spawn(CRATE, spawn).is_err());
        }
        let bad = ModelSpawn::at(at(f32::NAN, 1.0, 0.0));
        assert!(cx.spawn(CRATE, bad).is_err());
        assert_eq!(cx.objects().count(), 3);

        let [wall, loose, still] = ["wall 1", "model 1", "model 2"].map(|n| find(cx, n));
        let zone = cx.zone("pit").expect("a zone");
        assert!(!cx.remove(zone));
        for id in [wall, still, zone, ObjectId::GROUND] {
            assert!(!cx.apply_impulse(id, Vec3::X));
        }
        assert!(!cx.apply_impulse(loose, Vec3::splat(f32::NAN)));
        assert!(!cx.apply_impulse(loose, Vec3::X * f32::MAX));
        assert!(!cx.apply_impulse_at(loose, Vec3::X, Vec3::splat(f32::INFINITY)));
        assert_eq!(cx.velocity(loose).expect("it moves").linear, Vec3::ZERO);

        // Up to 500 models with the two of the level.
        for n in 0..498 {
            let x = (n % 25) as f32 * 2.0 - 40.0;
            let z = (n / 25) as f32 * 2.0 - 60.0;
            let spawned = cx.spawn(CRATE, ModelSpawn::at(at(x, 0.5, z)));
            assert!(spawned.is_ok(), "{n} {spawned:?}");
        }
        assert!(cx.spawn(CRATE, ModelSpawn::at(pose)).is_err());
        assert!(cx.remove(still));
        assert!(cx.spawn(CRATE, ModelSpawn::at(pose)).is_ok());
    });
    run.steps(3);
}

/// Spawns, pushes and removes.
fn busy(cx: &mut Tick, step: u32) {
    match step {
        1 => {
            cx.spawn(CRATE, movable(0.0, 2.5, 0.0)).expect("spawned");
            let hull = ModelSpawn {
                collider: ColliderKind::Hull,
                scale: 0.5,
                ..movable(0.2, 4.0, 0.1)
            };
            cx.spawn(CRATE, hull).expect("spawned");
            cx.spawn(CRATE, ModelSpawn::at(at(-3.0, 0.5, 0.0)))
                .expect("spawned");
        }
        30 => {
            let id = find(cx, "model 3");
            let point = cx.pose(id).expect("there").position + Vec3::Y * 0.4;
            assert!(cx.apply_impulse_at(id, Vec3::new(150.0, 100.0, 0.0), point));
            assert!(cx.apply_impulse(find(cx, "model 1"), Vec3::Z * 80.0));
        }
        50 => {
            assert!(cx.remove(find(cx, "model 2")));
            assert!(cx.remove(find(cx, "model 4")));
        }
        _ => {}
    }
}

#[test]
fn a_run_with_spawns_and_removals_repeats_also_after_a_restart() {
    let mut plain = game(|_, _| {});
    plain.steps(150);
    let mut first = game(busy);
    first.steps(150);
    let hash = first.state_hash();
    assert_ne!(hash, plain.state_hash());
    let mut second = game(busy);
    second.steps(150);
    assert_eq!(second.state_hash(), hash);

    // `restart_level` gives the level as loaded, and the same run again.
    assert!(first.hold(PlayerId::FIRST, "again", true));
    first.steps(1);
    assert!(first.hold(PlayerId::FIRST, "again", false));
    first.steps(150);
    assert_eq!(first.state_hash(), hash);
    // Spawned objects have new ids after a restart; all else is told the same.
    let told = |run: &Headless<Script>| {
        let events = run.game().events.iter();
        events
            .map(|&(step, event)| (step, std::mem::discriminant(&event)))
            .collect::<Vec<_>>()
    };
    assert_eq!(told(&first), told(&second));
}

#[test]
fn a_ray_hits_what_is_there_now() {
    let mut run = game(|cx, step| {
        if step != 0 {
            return;
        }
        let [loose, still] = ["model 1", "model 2"].map(|n| find(cx, n));
        let down =
            |cx: &Tick, x: f32, ignore| cx.ray(Vec3::new(x, 10.0, 0.0), -Vec3::Y, 50.0, ignore);
        let hit = down(cx, 0.0, None).expect("the crate");
        assert_eq!(hit.object, Some(loose));
        assert!((hit.distance - 9.0).abs() < 1e-3, "{hit:?}");
        assert!((hit.point - Vec3::Y).length() < 1e-3);
        assert!((hit.normal - Vec3::Y).length() < 1e-3);
        let ground = down(cx, 0.0, Some(loose)).expect("the ground");
        assert_eq!(ground.object, None);
        assert!((ground.distance - 10.0).abs() < 1e-3);
        assert_eq!(down(cx, 6.0, None).and_then(|h| h.object), Some(still));
        // Any length of the direction; a ray too short.
        let from = Vec3::new(0.0, 10.0, 0.0);
        assert_eq!(
            cx.ray(from, Vec3::Y * -7.0, 50.0, None).map(|h| h.distance),
            Some(hit.distance)
        );
        assert_eq!(cx.ray(from, -Vec3::Y, 5.0, None), None);
        assert_eq!(cx.ray(from, Vec3::ZERO, 5.0, None), None);
        assert_eq!(cx.ray(from, -Vec3::Y, f32::NAN, None), None);
        assert_eq!(cx.ray(Vec3::splat(f32::NAN), -Vec3::Y, 5.0, None), None);
        // Inside: at once.
        let inside = cx.ray(Vec3::new(0.0, 0.5, 0.0), Vec3::X, 5.0, None);
        assert_eq!(
            inside.map(|h| (h.object, h.distance)),
            Some((Some(loose), 0.0))
        );

        // Spawned, placed and removed are seen as they are, before any step.
        let new = cx.spawn(CRATE, movable(0.0, 3.0, 0.0)).expect("spawned");
        assert_eq!(down(cx, 0.0, None).and_then(|h| h.object), Some(new));
        assert!(cx.place(new, at(3.0, 3.0, 0.0)));
        assert_eq!(down(cx, 3.0, None).and_then(|h| h.object), Some(new));
        assert_eq!(down(cx, 0.0, None).and_then(|h| h.object), Some(loose));
        assert!(cx.remove(still));
        assert_eq!(down(cx, 6.0, None).and_then(|h| h.object), None);
    });
    run.steps(2);
}

fn contacts(run: &Headless<Script>) -> Vec<Event> {
    let events = run.game().events.iter().map(|&(_, event)| event);
    events
        .filter(|e| matches!(e, Event::ContactBegan { .. } | Event::ContactEnded { .. }))
        .collect()
}

#[test]
fn contacts_begin_and_end_once_and_a_crate_falls_when_its_support_goes() {
    let mut run = game(|cx, step| match step {
        0 => {
            cx.spawn(CRATE, movable(0.0, 1.6, 0.0)).expect("spawned");
        }
        600 => {
            assert!(cx.remove(find(cx, "model 1")));
        }
        _ => {}
    });
    run.steps(590);
    let ids = {
        let events = contacts(&run);
        let [Event::ContactBegan { object, other }] = events[..] else {
            panic!("one contact, not told of the ground: {events:?}");
        };
        assert!(Some(object) < other);
        (object, other)
    };
    run.steps(100);
    let events = contacts(&run);
    let (object, other) = ids;
    // The one that stayed has the smaller id of the two movers removed.
    assert_eq!(events.len(), 2, "{events:?}");
    assert_eq!(events[1], Event::ContactEnded { object, other });
    // It has fallen to the ground.
    let fallen = run.run.app.pose(other.expect("a crate")).expect("there");
    assert!(fallen.position.y < 0.6, "{fallen:?}");
}

#[test]
fn a_spawned_model_enters_zones_and_makes_impacts() {
    let mut run = game(|cx, step| match step {
        0 => {
            cx.spawn(CRATE, movable(-6.0, 6.0, 0.0)).expect("spawned");
        }
        100 => {
            assert!(cx.remove(find(cx, "model 3")));
        }
        _ => {}
    });
    run.steps(120);
    let id = |e: &Event| match *e {
        Event::Impact { object, .. } => Some(("impact", object)),
        Event::ZoneEntered { object, .. } => Some(("in", object)),
        Event::ZoneLeft { object, .. } => Some(("out", object)),
        _ => None,
    };
    let told: Vec<_> = run
        .game()
        .events
        .iter()
        .filter_map(|(_, e)| id(e))
        .collect();
    let kinds: Vec<_> = told.iter().map(|&(kind, _)| kind).collect();
    assert_eq!(kinds, ["in", "impact", "out"], "{told:?}");
    assert!(told.windows(2).all(|pair| pair[0].1 == pair[1].1));
}

/// The editor shows and changes the level as loaded.
#[cfg(feature = "editor")]
#[test]
fn the_editor_takes_the_level_back_to_as_loaded() {
    use crate::app::{App, KeyPress};
    use crate::game::window::GameApp;
    use crate::input::{Input, KeyCode};

    let script = Script {
        run: |cx, step| {
            if step == 0 && cx.time() == 0.0 && cx.saved("done").is_none() {
                cx.spawn(CRATE, movable(3.0, 2.0, 0.0)).expect("spawned");
                assert!(cx.remove(find(cx, "wall 1")));
                cx.save("done", true).expect("saved");
            }
        },
        step: 0,
        events: Vec::new(),
    };
    let run = program().headless(script).expect("it loads").run;
    let mut app = GameApp::new(run);
    let mut input = Input::default();
    app.step(&input);
    assert_eq!(app.run.app.scene().object_ids().count(), 3);
    assert_eq!(app.run.app.scene().world().props().len(), 1);
    let press = KeyPress {
        key: KeyCode::F1,
        pressed: true,
        repeat: false,
    };
    app.key(press, &mut input);
    app.update(&input, 1.0 / 60.0);
    let scene = app.run.app.scene();
    assert_eq!(scene.world().props().len(), 2);
    assert_eq!(scene.world().loose().len(), 1);
    assert!(scene.object("wall 1").is_some() && scene.object("model 3").is_none());
}

/// A zone made in the editor is one of the level: the game hears who is in it.
#[cfg(feature = "editor")]
#[test]
fn a_game_hears_of_a_zone_added_in_the_editor() {
    use crate::app::{App, KeyPress};
    use crate::editor::Spawn;
    use crate::game::window::GameApp;
    use crate::input::{Input, KeyCode};

    let script = Script {
        run: |_, _| {},
        step: 0,
        events: Vec::new(),
    };
    let run = program().headless(script).expect("it loads").run;
    let mut app = GameApp::new(run);
    let mut input = Input::default();
    app.step(&input);
    let f1 = KeyPress {
        key: KeyCode::F1,
        pressed: true,
        repeat: false,
    };
    app.key(f1, &mut input);
    app.update(&input, 1.0 / 60.0);
    let (editor, scene) = app.run.app.editing_parts();
    // Around the movable crate.
    let spawn = Spawn {
        at: Vec3::ZERO,
        facing: Vec3::X,
    };
    editor.add_zone(scene, spawn);
    let zone = editor.selected().expect("the new zone");
    assert!(editor.rename_zone(scene, zone, "goal"));
    app.key(f1, &mut input);
    for _ in 0..3 {
        app.step(&input);
    }
    assert_eq!(
        app.run.app.scene().world().passive.zones.id_of("goal"),
        Some(zone)
    );
    let entered = |(_, event): &(u32, Event)| matches!(event, Event::ZoneEntered { zone: of, .. } if *of == zone);
    assert!(
        app.run.game.events.iter().any(entered),
        "{:?}",
        app.run.game.events
    );
}
