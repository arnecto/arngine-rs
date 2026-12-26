//! Characters in the game API, on the level of `objects`: a wall across z = 20, a movable
//! crate at x = 0, a still one at x = 6 and the zone `pit` at x = -6.

use std::path::Path;

use glam::Vec3;

use super::objects::folder;
use crate::{
    CharacterSpawn, Event, Game, Headless, ModelSpawn, ObjectId, PlayerId, Pose, Program, Setup,
    Tick,
};

/// Walks as the keys say and notes what happens.
#[derive(Default)]
struct Walker {
    me: Option<ObjectId>,
    events: Vec<Event>,
}

const ACTIONS: [&str; 5] = ["ahead", "back", "side", "jump", "again"];

impl Game for Walker {
    fn load(&mut self, cx: &mut Setup) -> Result<(), crate::Error> {
        cx.level("objects")
    }

    fn start(&mut self, cx: &mut Tick) {
        self.events.clear();
        let spawn = CharacterSpawn::at(Vec3::new(-3.0, 0.0, 0.0));
        self.me = cx.spawn_character(None, spawn).ok();
    }

    fn event(&mut self, _cx: &mut Tick, event: Event) {
        self.events.push(event);
    }

    fn tick(&mut self, cx: &mut Tick) {
        const ME: PlayerId = PlayerId::FIRST;
        let me = self.me.expect("it was spawned");
        if cx.pressed(ME, "again") {
            cx.restart_level();
            return;
        }
        let side = f32::from(u8::from(cx.down(ME, "side")));
        let way = Vec3::new(cx.axis(ME, "back", "ahead"), 0.0, side);
        assert!(cx.walk(me, way * 4.0));
        if cx.pressed(ME, "jump") {
            cx.jump(me, 1.2);
        }
    }
}

fn program() -> Program {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let program = Program::new("characters").assets(assets).levels(folder());
    let add = |program: Program, action| program.action(action, &["R"]);
    ACTIONS.into_iter().fold(program, add)
}

fn walker() -> Headless<Walker> {
    program().headless(Walker::default()).expect("it loads")
}

fn hold(run: &mut Headless<Walker>, action: &str, steps: u32) {
    assert!(run.hold(PlayerId::FIRST, action, true));
    run.steps(steps);
    assert!(run.hold(PlayerId::FIRST, action, false));
}

fn place(run: &Headless<Walker>) -> Vec3 {
    let me = run.game().me.expect("it was spawned");
    let pose = run.run.app.scene().pose(me);
    pose.expect("it is there").position
}

#[test]
fn a_character_walks_into_zones_and_pushes_crates() {
    let mut run = walker();
    run.steps(5);
    hold(&mut run, "back", 60);
    let zone = |event: &Event| matches!(event, Event::ZoneEntered { .. });
    let me = run.game().me;
    let entered = run.game().events.iter().filter(|event| zone(event));
    assert_eq!(entered.count(), 1, "{:?}", run.game().events);
    hold(&mut run, "ahead", 240);
    let (feet, events) = (place(&run), &run.game().events);
    let left =
        |event: &&Event| matches!(event, Event::ZoneLeft { object, .. } if Some(*object) == me);
    assert_eq!(events.iter().filter(left).count(), 1);
    // The crate is before it and has been touched.
    let scene = run.run.app.scene();
    let crate_at = |name| {
        let id = scene.object(name).expect("it is there");
        scene.pose(id).expect("it is there").position
    };
    assert!(feet.x > 0.5, "{feet}");
    assert!((crate_at("model 1").x - feet.x - 0.8).abs() < 0.1, "{feet}");
    let touch = |event: &&Event| {
        matches!(event, Event::ContactBegan { object, other }
        if [Some(*object), *other].contains(&me))
    };
    assert!(events.iter().any(|event| touch(&event)), "{events:?}");
}

#[test]
fn the_same_keys_give_the_same_run_and_a_restart_a_first_one() {
    let round = |run: &mut Headless<Walker>| {
        let mut hashes = Vec::new();
        for (action, steps) in [
            ("ahead", 50),
            ("jump", 20),
            ("side", 40),
            ("ahead", 70),
            ("jump", 3),
            ("back", 60),
        ] {
            assert!(run.hold(PlayerId::FIRST, action, true));
            for _ in 0..steps {
                run.steps(1);
                hashes.push(run.state_hash());
            }
            run.hold(PlayerId::FIRST, action, false);
        }
        hashes
    };
    let mut first = walker();
    let hashes = round(&mut first);
    let changes = hashes.windows(2).filter(|pair| pair[0] != pair[1]);
    assert!(changes.count() > 200);
    assert_eq!(round(&mut walker()), hashes);
    hold(&mut first, "again", 1);
    assert_eq!(round(&mut first), hashes);
    assert_eq!(first.run.app.scene().world().characters().len(), 1);
}

/// Does what `run` says in each step.
struct Once(fn(&mut Tick, u32), u32);

impl Game for Once {
    fn load(&mut self, cx: &mut Setup) -> Result<(), crate::Error> {
        cx.level("objects")
    }

    fn tick(&mut self, cx: &mut Tick) {
        (self.0)(cx, self.1);
        self.1 += 1;
    }
}

fn steps(count: u32, run: fn(&mut Tick, u32)) {
    let mut game = program().headless(Once(run, 0)).expect("it loads");
    game.steps(count);
}

#[test]
fn a_character_is_an_object_with_a_name_a_place_and_a_model() {
    steps(40, |cx, step| {
        let spawn = CharacterSpawn {
            yaw: 90.0,
            ..CharacterSpawn::at(Vec3::new(2.0, 0.0, 5.0))
        };
        match step {
            0 => {
                let me = cx.spawn_character(None, spawn).expect("spawned");
                let there = CharacterSpawn::at(Vec3::new(2.0, 0.0, 8.0));
                let model = "models/soldier.glb";
                let other = cx.spawn_character(Some(model), there).expect("spawned");
                assert_eq!(cx.name(me).as_deref(), Some("character 1"));
                assert_eq!(cx.object("character 2"), Some(other));
                assert_eq!(cx.kind(me), Some("character"));
                assert_eq!((cx.model_of(me), cx.model_of(other)), (None, Some(model)));
                // A spawned model is one more model, not a character.
                let there = Pose {
                    position: Vec3::new(2.0, 5.0, 12.0),
                    rotation: glam::Quat::IDENTITY,
                };
                let model = cx.spawn("models/crate.glb", ModelSpawn::at(there));
                let model = model.expect("spawned");
                assert_eq!(cx.name(model).as_deref(), Some("model 3"));
                assert!(cx.objects().any(|id| id == me));
                assert!(!cx.is_movable(me) && !cx.apply_impulse(me, Vec3::X));
                assert!(!cx.on_ground(me) && !cx.on_ground(model));
                assert!(!cx.walk(model, Vec3::X) && !cx.jump(model, 1.0));
                assert!(!cx.turn(model, 5.0) && !cx.turn(me, f32::NAN));
                assert!(!cx.walk(me, Vec3::X * 51.0) && !cx.walk(me, Vec3::NAN));
            }
            2 => {
                let [me, other] = ["character 1", "character 2"].map(|n| cx.object(n).expect("it"));
                assert!(cx.on_ground(me));
                assert!(!cx.jump(me, 0.0) && !cx.jump(me, 21.0));
                // Through its eyes one sees the other, or oneself.
                let eyes = cx.pose(me).expect("a pose").position + Vec3::Y * 1.6;
                let hit = cx.ray(eyes, Vec3::Z, 50.0, None).expect("a hit");
                assert_eq!((hit.object, hit.distance), (Some(me), 0.0));
                let hit = cx.ray(eyes, Vec3::Z, 50.0, Some(me)).expect("a hit");
                assert_eq!(hit.object, Some(other));
                assert!((hit.distance - 2.7).abs() < 0.02, "{}", hit.distance);
                let ahead = cx.pose(me).expect("a pose").rotation * Vec3::X;
                assert!(ahead.distance(cx.direction(90.0, 0.0)) < 1e-5);
                assert!(cx.turn(me, -30.0) && cx.walk(me, Vec3::X * 2.0));
                let ahead = cx.pose(me).expect("a pose").rotation * Vec3::X;
                assert!(ahead.distance(cx.direction(-30.0, 0.0)) < 1e-5);
            }
            4 => {
                let me = cx.object("character 1").expect("it");
                let velocity = cx.velocity(me).expect("it has one").linear;
                assert!(velocity.distance(Vec3::X * 2.0) < 0.01, "{velocity}");
                // Upright, whatever is asked.
                let pose = Pose {
                    position: Vec3::new(9.0, 3.0, 9.0),
                    rotation: glam::Quat::from_rotation_x(1.0),
                };
                assert!(cx.place(me, pose));
                let pose = cx.pose(me).expect("a pose");
                assert_eq!(pose.position, Vec3::new(9.0, 3.0, 9.0));
                assert!((pose.rotation * Vec3::Y).y > 0.9999);
            }
            10 => {
                let me = cx.object("character 1").expect("it");
                assert!(cx.velocity(me).expect("it has one").linear.y < -0.5);
                assert!(cx.remove(me) && !cx.remove(me));
                assert_eq!((cx.pose(me), cx.velocity(me)), (None, None));
                assert!(!cx.walk(me, Vec3::X));
            }
            _ => {}
        }
    });
}

#[test]
fn what_cannot_be_a_character_is_refused() {
    steps(1, |cx, _| {
        let usual = CharacterSpawn::at(Vec3::ZERO);
        let place = |position| CharacterSpawn { position, ..usual };
        for (spawn, why) in [
            (place(Vec3::NAN), "the place is none"),
            (
                CharacterSpawn {
                    yaw: f32::NAN,
                    ..usual
                },
                "the place is none",
            ),
            (
                CharacterSpawn {
                    height: 0.1,
                    ..usual
                },
                "`height` must be from 0.5 to 3",
            ),
            (
                CharacterSpawn {
                    radius: f32::NAN,
                    ..usual
                },
                "`radius` must be from 0.1 to 1",
            ),
            (
                CharacterSpawn {
                    radius: 0.95,
                    ..usual
                },
                "`radius` and `step` must be at most half of `height`",
            ),
            (
                CharacterSpawn {
                    slope: 90.0,
                    ..usual
                },
                "`slope` must be from 0 to 80",
            ),
            (
                CharacterSpawn {
                    push: -1.0,
                    ..usual
                },
                "`push` must be from 0 to 10000",
            ),
        ] {
            let error = cx.spawn_character(None, spawn).expect_err(why);
            assert_eq!(error.to_string(), why);
        }
        for path in ["models/none.glb", "../a.glb", "models/crate.png"] {
            assert!(cx.spawn_character(Some(path), usual).is_err(), "{path}");
        }
        for _ in 0..64 {
            cx.spawn_character(None, usual).expect("there is room");
        }
        assert!(cx.spawn_character(None, usual).is_err());
    });
}
