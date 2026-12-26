use glam::{Quat, Vec3};

use super::*;
use crate::object::{Choice, Group, ObjectKind, Property, Section, Turns};
use crate::obstacle::{self, ObstacleKind, RAMP_ANGLE_DEG};
use crate::placement::AREA;

/// Entries of the engine's Add menu, in the order of `ObstacleKind::ALL`.
const WALL: usize = 0;
const PILLAR: usize = 1;
const RAMP: usize = 2;

fn at(x: f32) -> Vec3 {
    Vec3::new(x, 0.0, 0.0)
}

fn pose(x: f32) -> Pose {
    Pose {
        position: Vec3::new(x, 2.0, 1.0),
        rotation: Quat::from_rotation_y(0.3),
    }
}

/// The props are the ground and then the objects of the layout.
fn check(scene: &Scene, what: &str) {
    let props = scene.world().props();
    let objects = scene.layout().objects();
    assert_eq!(props.len(), 1 + objects.len(), "{what}");
    assert_eq!(props[0].id(), ObjectId::GROUND, "{what}");
    for (prop, object) in props[1..].iter().zip(objects) {
        assert_eq!(prop.id(), object.id, "{what}");
        let spec = prop_spec(object.object.kind).expect("an obstacle");
        assert_eq!(prop.half_extents(), spec.half_extents, "{what}");
    }
}

/// A level with a wall and a pillar.
fn level() -> Level {
    let mut scene = Scene::new();
    scene.add(WALL, at(0.0), Vec3::X);
    scene.add(PILLAR, at(5.0), Vec3::X);
    Level {
        objects: scene.capture(),
        ..Level::default()
    }
}

#[test]
fn the_props_follow_add_remove_and_undo() {
    let mut scene = Scene::new();
    scene.load(&level());
    check(&scene, "loaded");
    let start = scene.layout().clone();
    let [wall, pillar] = [0, 1].map(|i| start.objects()[i].id);

    let second = scene.add(WALL, at(9.0), Vec3::X).expect("room");
    assert_eq!(scene.object("wall 2"), Some(second));
    assert!(scene.remove(wall));
    assert!(!scene.remove(wall));
    scene.place(pillar, pose(-5.0));
    check(&scene, "edited");
    assert_eq!(scene.pose(pillar), Some(pose(-5.0)));
    assert_eq!(scene.object("wall 1"), None);

    let edited = scene.layout().clone();
    let edits = scene.edits();
    scene.set_layout(&start);
    assert_eq!(*scene.layout(), start);
    assert!(scene.edits() > edits);
    check(&scene, "undone");
    assert_eq!(scene.pose(pillar), Some(start.objects()[1].object.pose));
    scene.set_layout(&edited);
    assert_eq!(*scene.layout(), edited);
    check(&scene, "redone");
}

#[test]
fn what_stays_keeps_its_put_pose_through_undo() {
    let mut scene = Scene::new();
    scene.load(&level());
    let wall = scene.layout().objects()[0].id;
    let start = scene.layout().clone();
    assert!(scene.put(wall, pose(7.0)));
    scene.add(PILLAR, at(9.0), Vec3::X);
    scene.set_layout(&start);
    assert_eq!(scene.pose(wall), Some(pose(7.0)));
    assert_eq!(
        scene.layout().objects()[0].object.pose,
        start.objects()[0].object.pose
    );
    check(&scene, "undone");
}

#[test]
fn a_put_is_refused_for_no_place_and_kept_within_the_limits() {
    let mut scene = Scene::new();
    scene.load(&level());
    let wall = scene.layout().objects()[0].id;
    let start = scene.pose(wall).expect("it is there");
    let mut no_place = [start; 4];
    no_place[0].position.x = f32::NAN;
    no_place[1].position.y = f32::INFINITY;
    no_place[2].rotation = Quat::from_xyzw(f32::NAN, 0.0, 0.0, 1.0);
    no_place[3].rotation = Quat::from_xyzw(0.0, 0.0, 0.0, 0.0);
    for pose in no_place {
        assert!(!scene.put(wall, pose), "{pose:?}");
    }
    assert_eq!(scene.pose(wall), Some(start));
    assert_eq!(scene.moved().count(), 0);
    let mut far = start;
    far.position = Vec3::new(1.0e9, -5.0, -1.0e9);
    assert!(scene.put(wall, far));
    let at = scene.pose(wall).expect("it is there").position;
    assert_eq!((at.x, at.z), (AREA, -AREA));
    // Lifted to stand on the ground.
    assert!(at.y > 0.0);
}

#[test]
fn reset_gives_the_hash_of_a_fresh_load() {
    let level = level();
    let mut fresh = Scene::new();
    fresh.load(&level);
    fresh.advance();
    let mut scene = Scene::new();
    scene.add(RAMP, at(3.0), Vec3::X);
    scene.load(&level);
    let wall = scene.layout().objects()[0].id;
    assert_eq!(scene.state_hash(), fresh.state_hash());
    assert!(scene.put(wall, pose(8.0)));
    assert!(!scene.put(ObjectId::GROUND, pose(8.0)));
    scene.advance();
    assert_ne!(scene.state_hash(), fresh.state_hash());
    scene.reset();
    check(&scene, "reset");
    assert_eq!(scene.state_hash(), fresh.state_hash());
    assert_eq!(scene.pose(wall), fresh.pose(fresh.layout().objects()[0].id));
    assert_eq!(scene.world().ticks(), 0);
}

#[test]
fn put_objects_hash_in_layout_order_and_without_ids() {
    let level = level();
    let hash = |order: [usize; 2], poses: [Pose; 2], reloads: u32| {
        let mut scene = Scene::new();
        for _ in 0..=reloads {
            scene.load(&level);
        }
        for i in order {
            let id = scene.layout().objects()[i].id;
            assert!(scene.put(id, poses[i]));
        }
        scene.state_hash()
    };
    let poses = [pose(1.0), pose(2.0)];
    let first = hash([0, 1], poses, 0);
    assert_eq!(hash([1, 0], poses, 0), first);
    assert_eq!(hash([0, 1], poses, 2), first);
    assert_ne!(hash([0, 1], [poses[1], poses[0]], 0), first);
}

#[test]
fn a_ramp_rises_along_the_view_and_the_group_is_limited() {
    let mut scene = Scene::new();
    let ramp = scene.add(RAMP, at(1.0), Vec3::new(0.0, -5.0, -2.0));
    let pose = scene.pose(ramp.expect("room")).expect("it is there");
    let up = pose.rotation * Vec3::X;
    assert!(up.z < -0.9 && (up.y - RAMP_ANGLE_DEG.to_radians().sin()).abs() < 1e-6);
    let most = obstacle::MAX_OBSTACLES;
    for _ in 1..most {
        assert!(scene.add(WALL, at(0.0), Vec3::X).is_some());
    }
    assert_eq!(scene.add(WALL, at(0.0), Vec3::X), None);
    assert_eq!(
        scene.add(obstacle::CATALOG.additions.len(), at(0.0), Vec3::X),
        None
    );
    check(&scene, "full");
    // A level with more is cut.
    let mut level = Level {
        objects: scene.capture(),
        ..Level::default()
    };
    level.objects.extend(level.objects.clone());
    scene.load(&level);
    assert_eq!(scene.layout().objects().len(), most);
}

#[test]
fn restore_default_leaves_only_the_ground() {
    let mut scene = Scene::new();
    scene.load(&level());
    scene.restore_default();
    check(&scene, "default");
    assert!(scene.layout().objects().is_empty());
    assert!(scene.world().passive.zones.is_empty());
}

// The obstacles have no properties, so the rules for them are tried on a wall that has.

static WALL_WITH_PROPERTIES: Catalog = Catalog {
    groups: &[Group {
        title: "THINGS",
        many: "things",
        icon: &[],
        least: 0,
        most: 4,
        needed: "",
    }],
    kinds: &[ObjectKind {
        stands: Stands::FreeSpot,
        sections: SECTIONS,
        turns: Turns::Yaw,
        group: 0,
        name: "wall",
        called: |values| ["short", "tall"][values.choice("size")],
        bounds: |values| {
            let half = Vec3::new(0.5, [1.0, 3.0][values.choice("size")], 0.5);
            [-half, half]
        },
    }],
    additions: &[
        obstacle_entry("Short", &[]),
        obstacle_entry("Tall", &[("size", Value::Choice(1))]),
    ],
    older: None,
    objects: "thing",
    keys: "",
};

const fn obstacle_entry(
    label: &'static str,
    values: &'static [(&'static str, Value)],
) -> crate::object::Addition {
    crate::object::Addition {
        label,
        kind: "wall",
        values,
    }
}

const SECTIONS: &[Section] = &[Section {
    title: "Body",
    properties: &[
        Property {
            name: "size",
            label: "",
            hint: "",
            kind: PropertyKind::Choice(&[
                Choice {
                    name: "short",
                    label: "",
                    hint: "",
                },
                Choice {
                    name: "tall",
                    label: "",
                    hint: "",
                },
            ]),
            default: Value::Choice(0),
        },
        Property {
            name: "leads",
            label: "",
            hint: "",
            kind: PropertyKind::OnlyOne {
                take: "",
                taken: "",
                tag: "",
            },
            default: Value::Flag(false),
        },
    ],
}];

#[test]
fn numbers_the_only_one_and_limits_hold_for_any_kind() {
    assert_eq!(
        ObstacleKind::of(&WALL_WITH_PROPERTIES.kinds[0]),
        Some(ObstacleKind::Wall)
    );
    let mut scene = Scene::with_catalog(&WALL_WITH_PROPERTIES);
    let [a, b, c] = [0, 0, 1].map(|entry| scene.add(entry, at(0.0), Vec3::X).expect("room"));
    // A number for each name, and each new one beside the others.
    for name in ["short 1", "short 2", "tall 1"] {
        assert!(scene.object(name).is_some(), "{name}");
    }
    assert_ne!(
        scene.pose(a).map(|p| p.position),
        scene.pose(b).map(|p| p.position)
    );
    let leads = |scene: &Scene| [a, b, c].map(|id| scene.value(id, "leads"));
    let (yes, no) = (Some(Value::Flag(true)), Some(Value::Flag(false)));
    assert_eq!(leads(&scene), [yes, no, no]);
    scene.set_value(b, "leads", Value::Flag(true));
    assert_eq!(leads(&scene), [no, yes, no]);
    // It cannot be taken away, and goes on to the one in its place when its holder is
    // removed.
    scene.set_value(b, "leads", Value::Flag(false));
    assert_eq!(leads(&scene), [no, yes, no]);
    assert!(scene.remove(b));
    assert_eq!(scene.value(c, "leads"), yes);
    assert_eq!(scene.value(a, "leads"), no);
    // A value is limited, and a taller one is lifted out of the ground.
    scene.set_value(a, "size", Value::Choice(9));
    assert_eq!(scene.value(a, "size"), Some(Value::Choice(0)));
    scene.set_value(a, "size", Value::Choice(1));
    assert_eq!(scene.pose(a).map(|p| p.position.y), Some(3.0));
    scene.set_value(a, "unknown", Value::Choice(1));
    assert_eq!(scene.value(a, "unknown"), None);
}

fn crate_model() -> ModelRef {
    ModelRef {
        path: "models/crate.glb".into(),
        // The origin is not in the middle: it is half a metre above the bottom.
        bounds: [Vec3::new(-0.5, -0.5, -0.5), Vec3::new(0.5, 1.5, 0.5)],
    }
}

#[test]
fn a_model_rests_on_its_bottom_with_a_solid() {
    let mut scene = Scene::new();
    let props = scene.world().props().len();
    let id = scene
        .add_model(crate_model(), Vec3::new(3.0, 7.0, -2.0))
        .expect("there is room");
    assert_eq!(scene.world().props().len(), props);
    assert_eq!(scene.world().solids().len(), 1);
    assert_eq!(scene.object("model 1"), Some(id));
    let pose = scene.pose(id).expect("it is there");
    assert_eq!(pose.position, Vec3::new(3.0, 0.5, -2.0));
    // Twice the size, on the same bottom.
    scene.set_value(id, "scale", Value::Integer(200));
    assert_eq!(scene.pose(id).map(|pose| pose.position.y), Some(1.0));
    // A game can move it, which is part of the hash until the level begins again.
    let hash = scene.state_hash();
    let elsewhere = Pose {
        position: Vec3::new(8.0, 1.0, 0.0),
        ..pose
    };
    assert!(scene.put(id, elsewhere));
    assert_eq!(scene.pose(id), Some(elsewhere));
    assert_ne!(scene.state_hash(), hash);
    scene.reset();
    assert_eq!(scene.pose(id).map(|pose| pose.position.x), Some(3.0));
    assert_eq!(scene.state_hash(), hash);
    assert!(scene.remove(id));
    assert!(scene.layout().models().is_empty());
    assert!(scene.world().solids().is_empty());
}

#[test]
fn a_movable_model_falls_rests_and_goes_back() {
    let mut scene = Scene::new();
    let id = scene
        .add_model(crate_model(), Vec3::new(3.0, 0.0, 0.0))
        .expect("there is room");
    let still = scene.state_hash();
    scene.set_value(id, "motion", Value::Choice(1));
    assert!(scene.world().solids().is_empty());
    assert_eq!(scene.world().loose().len(), 1);
    let start = scene.state_hash();
    assert_ne!(start, still);
    // Lifted, it falls back to where it stood.
    let rest = scene.pose(id).expect("there");
    let high = Pose {
        position: rest.position + Vec3::Y * 2.0,
        ..rest
    };
    assert!(scene.put(id, high));
    for _ in 0..180 {
        scene.advance();
    }
    let at = scene.pose(id).expect("there").position;
    assert!(at.distance(rest.position) < 0.05, "{at}");
    scene.reset();
    assert_eq!(scene.state_hash(), start);
    scene.set_value(id, "motion", Value::Choice(0));
    assert!(scene.world().loose().is_empty());
    assert_eq!(scene.state_hash(), still);
    scene.set_value(id, "motion", Value::Choice(1));
    assert!(scene.remove(id));
    assert!(scene.world().loose().is_empty());
}

/// The bodies of the models follow them through a change of a property and undo.
#[test]
fn the_solids_follow_the_layout() {
    let mut scene = Scene::new();
    let ids = [3.0, 6.0].map(|x| {
        scene
            .add_model(crate_model(), Vec3::new(x, 0.0, 0.0))
            .expect("there is room")
    });
    let start = scene.layout().clone();
    let half = |scene: &Scene, at: usize| {
        let world = scene.world();
        let shape = world.physics.colliders[world.solids()[at].collider()].shape();
        shape.compute_local_aabb().half_extents().x
    };
    scene.set_value(ids[0], "scale", Value::Integer(200));
    assert_eq!([half(&scene, 0), half(&scene, 1)], [1.0, 0.5]);
    assert!(scene.remove(ids[0]));
    let edited = scene.layout().clone();
    scene.set_layout(&start);
    assert_eq!([half(&scene, 0), half(&scene, 1)], [0.5, 0.5]);
    let solids = scene.world().solids().iter().map(|s| s.id());
    assert_eq!(solids.collect::<Vec<_>>(), ids);
    scene.set_layout(&edited);
    assert_eq!(scene.world().solids().len(), 1);
    assert_eq!(scene.world().solids()[0].id(), ids[1]);
}

#[test]
fn a_level_with_a_model_is_read_back_as_it_was_written() {
    let mut scene = Scene::new();
    scene
        .add_model(crate_model(), Vec3::new(3.0, 0.0, 0.0))
        .expect("there is room");
    let level = Level {
        objects: scene.capture(),
        ..Level::default()
    };
    let text = level.to_json().expect("written");
    let read = Level::from_json(&text, scene.catalog()).expect("read");
    assert_eq!(read, level);
    let mut other = Scene::new();
    other.load(&read);
    assert_eq!(other.capture(), level.objects);
    let refused = |text: &str, why: &str| {
        let error = Level::from_json(text, scene.catalog()).expect_err("refused");
        assert!(error.to_string().contains(why), "{error}");
    };
    refused(
        &text.replace("models/crate.glb", "../crate.glb"),
        "inside `assets`",
    );
    let object = |kind: &str, model: &str| {
        format!(
            r#"{{"version": 3, "objects": [{{"kind": "{kind}", "number": 1,
            "position": [0, 2, 0], "rotation": [0, 0, 0, 1]{model}}}]}}"#
        )
    };
    let model = r#", "model": {"path": "a.glb", "min": [-1, -1, -1], "max": [1, 1, 1]}"#;
    refused(&object("wall", model), "only a model");
    refused(&object("model", ""), "it has no model");
}

/// A scene with a wall and a movable crate with its middle at `height`, thrown with
/// `velocity`; its bottom is 0.5 m below the middle.
fn thrown_crate(height: f32, velocity: Vec3) -> (Scene, ObjectId) {
    let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut scene = Scene::new();
    scene.set_assets(Some(assets));
    // The built-in effects alone, whatever files the assets have.
    scene.effects.load(None);
    scene.add(WALL, at(4.0), Vec3::X).expect("room");
    let model = scene.library.model_ref("models/crate.glb").expect("reads");
    let id = scene.add_model(model, at(0.0)).expect("there is room");
    scene.set_value(id, crate::model_object::MOTION, Value::Choice(1));
    let resting = scene.pose(id).expect("placed");
    scene.place(
        id,
        Pose {
            position: Vec3::new(0.0, height, 0.0),
            ..resting
        },
    );
    let body = scene.world.loose()[0].body();
    scene.world.physics.bodies[body].set_linvel(crate::base::to_rapier(velocity), true);
    (scene, id)
}

/// How many particles live after each of `steps` steps, and the state hash at the end.
fn watch(scene: &mut Scene, steps: usize) -> (Vec<usize>, u64) {
    let counts = (0..steps)
        .map(|_| {
            scene.advance();
            scene.effects.particles.alive().count()
        })
        .collect();
    (counts, scene.state_hash())
}

#[test]
fn a_landing_crate_throws_particles_and_a_resting_one_none() {
    let (mut scene, _) = thrown_crate(3.0, Vec3::ZERO);
    let (counts, _) = watch(&mut scene, 600);
    assert_eq!(counts[0], 0);
    let most = counts.iter().copied().max().expect("steps");
    assert!(most > 10, "{most}");
    // All is gone, and nothing new comes of the resting contact.
    assert_eq!(counts[400..].iter().max(), Some(&0));

    // One that stands on the ground from the start.
    let (mut scene, _) = thrown_crate(0.5, Vec3::ZERO);
    assert_eq!(watch(&mut scene, 120).0.iter().max(), Some(&0));
    // One that slides over it.
    let (mut scene, _) = thrown_crate(0.5, Vec3::Z * 4.0);
    assert_eq!(watch(&mut scene, 120).0.iter().max(), Some(&0));
}

#[test]
fn a_crate_that_hits_a_wall_hard_makes_effects_and_a_restart_clears_them() {
    let (mut scene, _) = thrown_crate(0.5, Vec3::X * 12.0);
    let (counts, _) = watch(&mut scene, 40);
    assert!(counts.iter().any(|&n| n > 30), "{counts:?}");
    scene.reset();
    assert_eq!(scene.effects.particles.alive().count(), 0);
}

#[test]
fn effects_and_their_switches_do_not_change_the_run() {
    let run = |switch: fn(&mut Scene)| {
        let (mut scene, id) = thrown_crate(2.0, Vec3::X * 9.0);
        switch(&mut scene);
        let (counts, hash) = watch(&mut scene, 300);
        let pose = scene.pose(id).expect("there");
        (counts.into_iter().max(), hash, pose)
    };
    let on = run(|_| {});
    let off = run(|scene| scene.set_effects(false));
    let none = run(|scene| {
        for effect in [
            BuiltinEffect::Sparks,
            BuiltinEffect::Dust,
            BuiltinEffect::Shards,
        ] {
            scene.set_effect(effect, false);
        }
    });
    let no_dust = run(|scene| scene.set_effect(BuiltinEffect::Dust, false));
    assert!(on.0 > Some(0));
    assert_eq!((off.0, none.0), (Some(0), Some(0)));
    assert!(no_dust.0 > Some(0) && no_dust.0 < on.0);
    for other in [off, none, no_dust] {
        assert_eq!((other.1, other.2), (on.1, on.2));
    }
}

/// A body that is no model, as a module has them, gets nothing where it hits the ground and
/// a prop: the module has its own effects for that.
#[test]
fn what_is_no_model_makes_no_effects_where_it_hits() {
    let (mut scene, _) = thrown_crate(0.5, Vec3::ZERO);
    let body = rapier3d::prelude::RigidBodyBuilder::dynamic()
        .translation(crate::base::to_rapier(Vec3::new(0.0, 3.0, 8.0)))
        .linvel(crate::base::to_rapier(Vec3::X * 12.0));
    let shape = rapier3d::prelude::ColliderBuilder::cuboid(0.5, 0.5, 0.5);
    scene.world.physics.insert(body, shape);
    scene
        .add(WALL, Vec3::new(4.0, 0.0, 8.0), Vec3::X)
        .expect("room");
    let (counts, _) = watch(&mut scene, 120);
    assert_eq!(counts.iter().max(), Some(&0));
}

/// An own effect of a file is emitted for its model only, is read again, and neither it nor
/// the switch of all effects changes a run.
#[test]
fn an_own_effect_file_is_emitted_read_again_and_changes_no_run() {
    let folder = std::env::temp_dir().join(format!("arngine-scene-effects-{}", std::process::id()));
    let effects = folder.join("effects");
    std::fs::create_dir_all(&effects).expect("a folder for a test");
    let write = |text: &str| std::fs::write(effects.join("own.json"), text).expect("written");
    let run = |text: &str, on: bool| {
        write(text);
        let (mut scene, _) = thrown_crate(2.0, Vec3::X * 9.0);
        scene.effects.load(Some(&folder));
        for effect in [
            BuiltinEffect::Sparks,
            BuiltinEffect::Dust,
            BuiltinEffect::Shards,
        ] {
            scene.set_effect(effect, false);
        }
        scene.set_effects(on);
        let (counts, hash) = watch(&mut scene, 120);
        (counts.into_iter().max().unwrap_or(0), hash, scene)
    };
    let of = |model: &str| {
        format!(r#"{{"shape": "dust", "count": 40, "trigger": {{"model": "{model}"}}}}"#)
    };
    let (most, hash, mut scene) = run(&of("models/crate.glb"), true);
    assert!(most > 0);
    let other = run(&of("models/other.glb"), true);
    let off = run(&of("models/crate.glb"), false);
    assert_eq!((other.0, off.0), (0, 0));
    assert_eq!((other.1, off.1), (hash, hash));

    // Read again: the next impacts are of the new file.
    write(r#"{"shape": "dust", "count": 0, "trigger": {}}"#);
    scene.effects.load(Some(&folder));
    scene.reset();
    let body = scene.world.loose()[0].body();
    scene.world.physics.bodies[body].set_linvel(crate::base::to_rapier(Vec3::X * 9.0), true);
    assert_eq!(watch(&mut scene, 120).0.into_iter().max(), Some(0));
    std::fs::remove_dir_all(&folder).expect("removed");
}

#[test]
fn a_shown_pose_is_a_picture_only_and_goes_with_its_object() {
    let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut scene = Scene::new();
    scene.set_assets(Some(assets));
    let spawn = |scene: &mut Scene, file: &str, x: f32, movable: bool| {
        let spawn = crate::game::ModelSpawn {
            movable,
            ..crate::game::ModelSpawn::at(pose(x))
        };
        scene.spawn_model(file, &spawn).expect("it is there")
    };
    // One that falls, so that the hash has something in it.
    let soldier = spawn(&mut scene, "models/soldier_rigged.glb", 0.0, true);
    let raider = spawn(&mut scene, "models/raider_rigged.glb", 4.0, false);
    let still = spawn(&mut scene, "models/crate.glb", 8.0, false);
    let hash = scene.state_hash();

    scene.show_pose(soldier, "run", 0.2).expect("it has one");
    scene.show_pose(raider, "death", 9.0).expect("it has one");
    scene.show_pose(soldier, "walk", 0.4).expect("it has one");
    let shown: Vec<_> = scene.runtime.shown().iter().map(|(id, _)| *id).collect();
    assert_eq!(shown, [soldier, raider]);
    assert_eq!(scene.runtime.shown()[0].1.time, 0.4);
    assert_eq!(scene.state_hash(), hash);

    let mut refused = |id, clip: &str, time, part: &str| {
        let error = scene.show_pose(id, clip, time).expect_err(part);
        assert!(error.contains(part), "{error}");
    };
    refused(soldier, "swim", 0.0, "\"swim\", only: idle, ");
    refused(soldier, "run", f32::NAN, "no number");
    refused(still, "run", 0.0, "no bones");
    assert_eq!(scene.runtime.shown().len(), 2);

    assert!(scene.despawn(raider));
    assert_eq!(scene.runtime.shown().len(), 1);
    assert!(scene.show_pose(raider, "run", 0.0).is_err());
    scene.reset();
    assert!(scene.runtime.shown().is_empty());
}
