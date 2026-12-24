//! Two modules and obstacles in one scene.

use std::fs;

use glam::{Quat, Vec3};
use rapier3d::prelude::{ColliderBuilder, RigidBodyBuilder, RigidBodyHandle, Vector};

use super::*;
use crate::editor::{self, Editor, Spawn};
use crate::level;
use crate::object::{Addition, Group, Turns, Values};
use crate::sun::Sun;

const fn group(title: &'static str) -> Group {
    Group {
        title,
        many: title,
        icon: &[],
        least: 0,
        most: 4,
        needed: "",
    }
}

const fn kind(name: &'static str, called: fn(&Values) -> &'static str) -> ObjectKind {
    ObjectKind {
        name,
        group: 0,
        turns: Turns::Yaw,
        stands: Stands::FreeSpot,
        sections: &[],
        called,
        bounds: |_| [Vec3::splat(-0.5), Vec3::splat(0.5)],
    }
}

static BALLS: Catalog = Catalog {
    groups: &[group("BALLS")],
    kinds: &[kind("test.ball", |_| "ball")],
    additions: &[Addition {
        label: "Ball",
        kind: "test.ball",
        values: &[],
    }],
    older: None,
    objects: "ball",
    keys: "B throws",
};

static CUBES: Catalog = Catalog {
    groups: &[group("CUBES")],
    kinds: &[kind("test.cube", |_| "cube")],
    additions: &[Addition {
        label: "Cube",
        kind: "test.cube",
        values: &[],
    }],
    older: None,
    objects: "cube",
    keys: "",
};

/// Falling bodies; `N` tells the two modules apart.
struct Bodies<const N: usize> {
    bodies: Vec<(SceneObject, RigidBodyHandle)>,
    stepped: bool,
}

impl<const N: usize> Bodies<N> {
    fn new() -> Box<Self> {
        Box::new(Self {
            bodies: Vec::new(),
            stepped: false,
        })
    }

    fn insert(world: &mut World, object: &SceneObject) -> RigidBodyHandle {
        let at = object.object.pose.position;
        let body = RigidBodyBuilder::dynamic().translation(Vector::new(at.x, at.y, at.z));
        world.physics.insert(body, ColliderBuilder::ball(0.5)).0
    }
}

impl<const N: usize> System for Bodies<N> {
    fn before_step(&mut self, _world: &mut World) {
        self.stepped = true;
    }

    fn after_step(&mut self, _world: &mut World) {}

    fn hash(&self, world: &World, hasher: &mut Fnv1a64) {
        for &(_, body) in &self.bodies {
            for value in world.physics.bodies[body].translation().to_array() {
                hasher.write(&value.to_bits().to_le_bytes());
            }
        }
    }
}

impl<const N: usize> SceneModule for Bodies<N> {
    fn catalog(&self) -> &'static Catalog {
        [&BALLS, &CUBES][N]
    }

    fn build(&mut self, world: &mut World, objects: &[SceneObject]) {
        self.stepped = false;
        self.bodies = objects
            .iter()
            .map(|object| (object.clone(), Self::insert(world, object)))
            .collect();
    }

    fn change(&mut self, world: &mut World, objects: &[SceneObject]) {
        let mut before = std::mem::take(&mut self.bodies);
        for object in objects {
            let body = match before.iter().position(|(old, _)| old.id == object.id) {
                Some(found) => before.remove(found).1,
                None => Self::insert(world, object),
            };
            self.bodies.push((object.clone(), body));
        }
        for (_, body) in before {
            world.physics.remove_body(body);
        }
    }

    fn put(&mut self, _world: &mut World, _id: ObjectId, _pose: Pose) {}

    fn pose(&self, world: &World, id: ObjectId) -> Option<Pose> {
        let (object, body) = self.bodies.iter().find(|(object, _)| object.id == id)?;
        let at = world.physics.bodies[*body].translation();
        Some(Pose {
            position: Vec3::new(at.x, at.y, at.z),
            rotation: object.object.pose.rotation,
        })
    }

    fn movers(&self, world: &World, each: &mut dyn FnMut(ObjectId, Vec3)) {
        for (object, _) in &self.bodies {
            if let Some(pose) = self.pose(world, object.id) {
                each(object.id, pose.position);
            }
        }
    }

    fn events(&self, each: &mut dyn FnMut(ModuleEvent)) {
        for (object, _) in self.bodies.iter().take(usize::from(self.stepped)) {
            each(ModuleEvent {
                name: ["test.balls", "test.cubes"][N],
                object: object.id,
                other: None,
                part: "",
                position: Vec3::ZERO,
                amount: 0.0,
            });
        }
    }
}

fn scene() -> Scene {
    let modules: Vec<Box<dyn SceneModule>> = vec![Bodies::<0>::new(), Bodies::<1>::new()];
    Scene::with_modules(modules).expect("they join")
}

/// Entries of the joined Add menu.
const BALL: usize = 0;
const CUBE: usize = 1;
const WALL: usize = 2;

fn at(x: f32) -> Spawn {
    Spawn {
        at: Vec3::new(x, 0.0, 0.0),
        facing: Vec3::X,
    }
}

/// A wall, a cube and a ball, added in this order.
fn filled() -> (Editor<Scene>, Scene) {
    let (mut editor, mut scene) = (Editor::default(), scene());
    editor.toggle();
    for (addition, x) in [(WALL, 0.0), (CUBE, 4.0), (BALL, 8.0)] {
        editor.add(&mut scene, addition, at(x));
    }
    (editor, scene)
}

fn names(scene: &Scene) -> Vec<String> {
    scene.capture().iter().map(LevelObject::name).collect()
}

/// The names of the things of the bodies of the world, in the order of the physics.
fn order(scene: &Scene) -> Vec<f32> {
    let bodies = scene.world().physics.bodies.iter();
    bodies
        .map(|(_, body)| body.translation().x.round())
        .collect()
}

#[test]
fn catalogs_join_and_the_bodies_are_built_in_order() {
    let (_, mut scene) = filled();
    let catalog = scene.catalog();
    let titles: Vec<_> = catalog.groups.iter().map(|group| group.title).collect();
    assert_eq!(titles, ["BALLS", "CUBES", "OBSTACLES", "MODELS"]);
    assert_eq!(catalog.objects, "obstacle or ball or cube");
    assert_eq!(catalog.keys, "B throws");
    assert_eq!(names(&scene), ["ball 1", "cube 1", "wall 1"]);
    scene.reset();
    // The ground, the engine's objects, then each module's.
    assert_eq!(order(&scene), [0.0, 0.0, 8.0, 4.0]);
}

#[test]
fn undo_and_redo_change_the_modules_and_the_props() {
    let (mut editor, mut scene) = filled();
    let mut sun = Sun::default();
    let full = scene.layout().clone();
    for _ in 0..3 {
        editor.undo(&mut scene, &mut sun);
    }
    assert!(names(&scene).is_empty());
    assert_eq!(scene.world().physics.bodies.len(), 1);
    for _ in 0..3 {
        editor.redo(&mut scene, &mut sun);
    }
    assert_eq!(*scene.layout(), full);
    assert_eq!(scene.world().physics.bodies.len(), 4);
    let ball = scene.object("ball 1").expect("it is there");
    assert!(scene.remove(ball));
    assert_eq!(names(&scene), ["cube 1", "wall 1"]);
    assert_eq!(scene.pose(ball), None);
}

#[test]
fn a_level_with_both_is_saved_and_loaded() {
    let (_, scene) = filled();
    let saved = editor::capture(&scene, Sun::default());
    let name = format!("arngine-scene-modules-{}.json", std::process::id());
    let path = std::env::temp_dir().join(name);
    level::save_file(&path, &saved, scene.catalog()).expect("saved");
    let read = level::load_file(&path, scene.catalog()).expect("read");
    let _ = fs::remove_file(&path);
    assert_eq!(read, saved);
    let mut other = self::scene();
    other.load(&read);
    assert_eq!(editor::capture(&other, Sun::default()), saved);
    assert!(other.object("cube 1").is_some());
    for _ in 0..30 {
        other.advance();
    }
    let ball = other.object("ball 1").expect("it is there");
    assert!(other.pose(ball).expect("a pose").position.y < saved.objects[0].pose.position.y + 0.01);
}

#[test]
fn events_and_movers_come_in_the_order_of_the_modules() {
    let (_, mut scene) = filled();
    scene.advance();
    let mut told = Vec::new();
    scene.events(&mut |event| told.push(event.name));
    assert_eq!(told, ["test.balls", "test.cubes"]);
    let wall = scene.object("wall 1").expect("it is there");
    let put = Pose {
        position: Vec3::new(1.0, 2.0, 0.0),
        rotation: Quat::IDENTITY,
    };
    assert!(scene.put(wall, put));
    let mut movers = Vec::new();
    scene.movers(&mut |id, _| movers.push(Some(id)));
    let wanted = ["ball 1", "cube 1", "wall 1"].map(|name| scene.object(name));
    assert_eq!(movers, wanted);
}

#[test]
fn a_module_of_its_type_is_reached() {
    let (_, mut scene) = filled();
    let (balls, _) = scene.module::<Bodies<0>>().expect("there");
    assert_eq!(balls.bodies.len(), 1);
    assert!(scene.module_mut::<Bodies<1>>().is_some());
}

#[test]
fn a_kind_of_one_name_in_two_modules_is_refused() {
    let modules: Vec<Box<dyn SceneModule>> = vec![Bodies::<0>::new(), Bodies::<0>::new()];
    let error = Scene::with_modules(modules).err().expect("refused");
    assert!(error.contains("test.ball"), "{error}");
}
