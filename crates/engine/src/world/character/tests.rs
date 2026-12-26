//! What a character does with walls, steps, slopes, crates and other characters.

use rapier3d::prelude::TriMeshFlags;

use super::*;
use crate::random::XorShift64Star;
use crate::world::{PropLook, PropSpec, SolidSpec, System};

struct Nothing;

impl System for Nothing {
    fn before_step(&mut self, _world: &mut World) {}
    fn after_step(&mut self, _world: &mut World) {}
    fn hash(&self, _world: &World, _hasher: &mut Fnv1a64) {}
}

fn spec(half_extents: Vec3) -> PropSpec {
    PropSpec {
        half_extents,
        friction: 0.6,
        restitution: 0.1,
        look: PropLook::plain([0.5; 3]),
    }
}

fn at(x: f32, y: f32, z: f32) -> Pose {
    Pose {
        position: Vec3::new(x, y, z),
        rotation: Quat::IDENTITY,
    }
}

/// The ground at y = 0 and nothing else.
fn world() -> World {
    World::new(spec(Vec3::new(100.0, 0.5, 100.0)), Vec3::NEG_Y * 0.5)
}

fn add_box(world: &mut World, half_extents: Vec3, pose: Pose) -> ObjectId {
    let id = world.ids.issue();
    world.add_prop(id, spec(half_extents), pose);
    id
}

fn add_crate(world: &mut World, half: f32, mass: f32, pose: Pose) -> ObjectId {
    let id = world.ids.issue();
    let spec = SolidSpec {
        shape: SharedShape::cuboid(half, half, half),
        offset: Vec3::ZERO,
        bounds: [Vec3::splat(-half), Vec3::splat(half)],
        is_box: true,
        friction: 0.6,
        restitution: 0.1,
        mass: Some(mass),
    };
    world.insert_solid(usize::MAX, id, spec, pose);
    id
}

fn add(world: &mut World, pose: Pose) -> ObjectId {
    let id = world.ids.issue();
    world.add_character(id, CharacterSpec::default(), pose);
    id
}

fn run(world: &mut World, steps: u32) {
    for _ in 0..steps {
        world.step(&mut Nothing);
    }
}

fn feet(world: &World, id: ObjectId) -> Vec3 {
    world.solid_pose(id).expect("it is there").position
}

fn on_ground(world: &World, id: ObjectId) -> bool {
    world.character(id).expect("it is there").on_ground()
}

/// A slab whose top rises by `degrees` along +x from the ground at x = 2.
fn add_slope(world: &mut World, degrees: f32) {
    let turn = Quat::from_rotation_z(degrees.to_radians());
    let half = Vec3::new(10.0, 0.5, 5.0);
    let pose = Pose {
        position: Vec3::X * 2.0 + turn * Vec3::new(half.x, -half.y, 0.0),
        rotation: turn,
    };
    add_box(world, half, pose);
}

#[test]
fn it_falls_stands_walks_and_stops() {
    let mut world = world();
    let me = add(&mut world, at(0.0, 1.0, 0.0));
    run(&mut world, 1);
    assert!(!on_ground(&world, me));
    run(&mut world, 60);
    assert!(on_ground(&world, me));
    let stood = feet(&world, me);
    assert!(stood.abs_diff_eq(Vec3::ZERO, 0.005), "{stood}");
    run(&mut world, 300);
    assert_eq!(feet(&world, me), stood, "it creeps");

    world.walk(me, Vec3::new(3.0, 7.0, 4.0));
    for _ in 0..60 {
        run(&mut world, 1);
        assert!(on_ground(&world, me));
    }
    let gone = feet(&world, me) - stood;
    assert!(gone.abs_diff_eq(Vec3::new(3.0, 0.0, 4.0), 0.02), "{gone}");
    let velocity = world.character(me).expect("it is there").velocity();
    assert!(velocity.abs_diff_eq(Vec3::new(3.0, 0.0, 4.0), 0.01));
    world.walk(me, Vec3::ZERO);
    let stopped = feet(&world, me);
    run(&mut world, 60);
    assert!(feet(&world, me).abs_diff_eq(stopped, 1e-3));
}

#[test]
fn it_stands_on_a_floor_that_it_was_put_on() {
    // The first step knows the world, though no physics step has been.
    let mut world = world();
    let me = add(&mut world, at(0.0, 0.0, 0.0));
    let wall = add_box(&mut world, Vec3::new(0.1, 2.0, 2.0), at(0.45, 2.0, 0.0));
    world.walk(me, Vec3::X * 10.0);
    run(&mut world, 1);
    assert!(on_ground(&world, me));
    run(&mut world, 1);
    assert!(feet(&world, me).abs_diff_eq(Vec3::X * 0.04, 0.01));
    // A wall that is moved is where it is put, at once.
    world.place_prop(wall, at(2.45, 2.0, 0.0));
    run(&mut world, 1);
    assert!(feet(&world, me).x > 0.15);
    // Taken out: gone.
    world.remove_prop(wall);
    run(&mut world, 60);
    assert!(feet(&world, me).x > 9.0);
}

#[test]
fn no_wall_lets_it_through_however_it_comes() {
    for speed in [1.0, 5.0, 50.0_f32] {
        for degrees in [0.0, 20.0, 45.0, 80.0_f32] {
            let mut world = world();
            // Thinner than a step of the fastest.
            add_box(&mut world, Vec3::new(0.02, 2.0, 50.0), at(2.0, 2.0, 0.0));
            let me = add(&mut world, at(0.0, 0.0, 0.0));
            run(&mut world, 1);
            let (sin, cos) = degrees.to_radians().sin_cos();
            world.walk(me, Vec3::new(cos, 0.0, sin) * speed);
            let steps = (4.0 / (speed * cos) * 60.0) as u32 + 10;
            run(&mut world, steps.min(600));
            let feet = feet(&world, me);
            let clear = 2.0 - 0.02 - 0.3 - SKIN;
            assert!((feet.x - clear).abs() < 0.01, "{speed} {degrees}: {feet}");
            assert!(feet.y.abs() < 0.01, "{speed} {degrees}: {feet}");
            // Along the wall it goes on.
            let along = speed * sin * steps.min(600) as f32 * DT;
            assert!(
                (feet.z - along).abs() < along * 0.05 + 0.06,
                "{speed} {degrees}: {feet}, not {along}"
            );
        }
    }
}

#[test]
fn a_corner_holds_it() {
    let mut world = world();
    add_box(&mut world, Vec3::new(0.1, 2.0, 5.0), at(2.0, 2.0, 0.0));
    add_box(&mut world, Vec3::new(5.0, 2.0, 0.1), at(0.0, 2.0, 2.0));
    let me = add(&mut world, at(0.0, 0.0, 0.0));
    world.walk(me, Vec3::new(4.0, 0.0, 3.0));
    run(&mut world, 120);
    let cornered = feet(&world, me);
    run(&mut world, 120);
    let later = feet(&world, me);
    assert!(
        cornered.abs_diff_eq(Vec3::new(1.59, 0.0, 1.59), 0.01),
        "{cornered}"
    );
    assert!(later.abs_diff_eq(cornered, 2e-3), "{cornered} {later}");
}

#[test]
fn it_goes_up_and_down_steps_but_not_a_wall_of_half_a_metre() {
    for (height, climbs) in [
        (0.05, true),
        (0.15, true),
        (0.25, true),
        (0.34, true),
        (0.5, false),
    ] {
        let mut world = world();
        for step in 0..5 {
            let top = height * (step + 1) as f32;
            let half = Vec3::new(0.15, top * 0.5, 2.0);
            add_box(
                &mut world,
                half,
                at(2.15 + 0.3 * step as f32, top * 0.5, 0.0),
            );
        }
        let top = height * 5.0;
        add_box(
            &mut world,
            Vec3::new(1.0, top * 0.5, 2.0),
            at(4.5, top * 0.5, 0.0),
        );
        let me = add(&mut world, at(0.0, 0.0, 0.0));
        run(&mut world, 1);
        world.walk(me, Vec3::X * 4.0);
        run(&mut world, 60);
        let stood = feet(&world, me);
        if !climbs {
            assert!(stood.x < 1.8 && stood.y < 0.01, "{height}: {stood}");
            continue;
        }
        assert!((stood.y - top).abs() < 0.02, "{height}: {stood}");
        // Down again without a fall.
        world.walk(me, Vec3::NEG_X * 2.0);
        for _ in 0..120 {
            run(&mut world, 1);
            assert!(on_ground(&world, me), "{height}: {}", feet(&world, me));
        }
        assert!(feet(&world, me).y.abs() < 0.01);
    }
}

#[test]
fn it_climbs_what_is_no_steeper_than_its_slope() {
    for degrees in [10.0, 30.0, 42.0_f32] {
        let mut world = world();
        add_slope(&mut world, degrees);
        let me = add(&mut world, at(0.0, 0.0, 0.0));
        run(&mut world, 1);
        world.walk(me, Vec3::X * 3.0);
        run(&mut world, 120);
        let high = feet(&world, me);
        let on_slope = (high.x - 2.0) * degrees.to_radians().tan();
        assert!(high.x > 4.0, "{degrees}: {high}");
        // The round foot is a little above the point under its middle.
        assert!(
            (high.y - on_slope).abs() < 0.15,
            "{degrees}: {high}, {on_slope}"
        );
        // It stands there and does not slide.
        world.walk(me, Vec3::ZERO);
        run(&mut world, 1);
        let stood = feet(&world, me);
        run(&mut world, 120);
        assert!(feet(&world, me).abs_diff_eq(stood, 0.01), "{degrees}");
        assert!(on_ground(&world, me));
        // Down without hops.
        world.walk(me, Vec3::NEG_X * 5.0);
        for _ in 0..60 {
            run(&mut world, 1);
            assert!(on_ground(&world, me), "{degrees}");
        }
        assert!(feet(&world, me).y.abs() < 0.01, "{degrees}");
    }
}

#[test]
fn a_steep_slope_cannot_be_walked_or_jumped_up() {
    for degrees in [50.0, 60.0, 75.0_f32] {
        let mut world = world();
        add_slope(&mut world, degrees);
        let me = add(&mut world, at(0.0, 0.0, 0.0));
        run(&mut world, 1);
        world.walk(me, Vec3::X * 5.0);
        let mut highest = 0.0_f32;
        for _ in 0..600 {
            world.jump(me, 0.5);
            run(&mut world, 1);
            highest = highest.max(feet(&world, me).y);
        }
        assert!(highest < 1.0, "{degrees}: {highest}");
        // Put on it, it slides down.
        let up = Vec3::new(6.0, 4.0 * degrees.to_radians().tan() + 0.5, 0.0);
        world.walk(me, Vec3::ZERO);
        world.place_character(me, at(up.x, up.y, up.z));
        run(&mut world, 240);
        let feet = feet(&world, me);
        assert!(feet.y < 0.05 && on_ground(&world, me), "{degrees}: {feet}");
    }
}

#[test]
fn it_jumps_as_high_as_it_is_told_and_only_from_the_ground() {
    let mut world = world();
    let me = add(&mut world, at(0.0, 0.0, 0.0));
    run(&mut world, 1);
    for height in [0.2, 1.0, 3.0] {
        assert!(world.jump(me, height));
        let (mut highest, mut steps) = (0.0_f32, 0);
        loop {
            run(&mut world, 1);
            highest = highest.max(feet(&world, me).y);
            steps += 1;
            if on_ground(&world, me) {
                break;
            }
            assert!(!world.jump(me, height), "from the air");
        }
        assert!((highest - height).abs() < 0.03, "{height}: {highest}");
        let time = 2.0 * (2.0 * height / GRAVITY).sqrt() * 60.0;
        assert!(
            (steps as f32 - time).abs() < 2.0,
            "{height}: {steps}, {time}"
        );
    }
    // Against a ceiling it comes down at once.
    add_box(&mut world, Vec3::new(2.0, 0.1, 2.0), at(0.0, 2.4, 0.0));
    assert!(world.jump(me, 3.0));
    run(&mut world, 20);
    let highest = feet(&world, me).y;
    assert!(highest < 0.5, "{highest}");
    run(&mut world, 30);
    assert!(on_ground(&world, me));
}

#[test]
fn it_jumps_onto_a_box_and_steers_little_in_the_air() {
    let mut world = world();
    add_box(&mut world, Vec3::new(1.0, 0.5, 1.0), at(3.0, 0.5, 0.0));
    let me = add(&mut world, at(1.0, 0.0, 0.0));
    run(&mut world, 1);
    world.walk(me, Vec3::X * 4.0);
    run(&mut world, 5);
    world.jump(me, 1.2);
    run(&mut world, 20);
    world.walk(me, Vec3::ZERO);
    run(&mut world, 40);
    let stood = feet(&world, me);
    assert!(
        (stood.y - 1.0).abs() < 0.01 && on_ground(&world, me),
        "{stood}"
    );
    // In the air it keeps its speed and turns a little at a time.
    world.walk(me, Vec3::X * 4.0);
    world.jump(me, 1.0);
    run(&mut world, 1);
    world.walk(me, Vec3::NEG_X * 4.0);
    run(&mut world, 5);
    let velocity = world.character(me).expect("it is there").velocity();
    assert!(velocity.x > 2.0 && velocity.x < 4.0, "{velocity}");
}

#[test]
fn it_pushes_a_crate_with_a_limited_force() {
    let shoved = |mass: f32, half: f32| {
        let mut world = world();
        let crate_id = add_crate(&mut world, half, mass, at(2.0, half, 0.0));
        let me = add(&mut world, at(0.0, 0.0, 0.0));
        run(&mut world, 30);
        let before = feet(&world, crate_id);
        world.walk(me, Vec3::X * 3.0);
        for _ in 0..240 {
            run(&mut world, 1);
            let crate_body = world.solid(crate_id).expect("it is there").body();
            let speed = world.physics.bodies[crate_body].linvel().x;
            assert!(speed < 3.3, "{mass}: {speed}");
            // They never share a place.
            let gap = feet(&world, crate_id).x - half - feet(&world, me).x - 0.3;
            assert!(gap > -0.02, "{mass}: {gap}");
        }
        let pose = world.solid_pose(crate_id).expect("it is there");
        assert!((pose.rotation * Vec3::Y).y > 0.99, "{mass}: it fell over");
        pose.position.x - before.x
    };
    let light = shoved(100.0, 0.5);
    assert!(light > 5.0, "{light}");
    let small = shoved(20.0, 0.4);
    assert!(small > 5.0, "{small}");
    let heavy = shoved(800.0, 1.0);
    assert!(heavy < 0.05, "{heavy}");
}

#[test]
fn a_crate_that_falls_on_it_or_flies_at_it_does_not_go_through() {
    let mut world = world();
    let me = add(&mut world, at(0.0, 0.0, 0.0));
    let above = add_crate(&mut world, 0.5, 100.0, at(0.0, 4.0, 0.0));
    run(&mut world, 120);
    assert!(feet(&world, me).abs_diff_eq(Vec3::ZERO, 0.3));
    assert!(feet(&world, above).y > 0.4);
    let flying = add_crate(&mut world, 0.5, 100.0, at(-8.0, 1.0, 0.0));
    let body = world.solid(flying).expect("it is there").body();
    world.physics.bodies[body].set_linvel(to_rapier(Vec3::X * 20.0), true);
    run(&mut world, 60);
    assert!(feet(&world, flying).x < 0.0);
    assert!(feet(&world, me).y > -0.01 && on_ground(&world, me));
}

#[test]
fn characters_stop_each_other() {
    let mut world = world();
    let one = add(&mut world, at(-2.0, 0.0, 0.0));
    let two = add(&mut world, at(2.0, 0.0, 0.02));
    run(&mut world, 1);
    world.walk(one, Vec3::X * 5.0);
    world.walk(two, Vec3::NEG_X * 5.0);
    for _ in 0..180 {
        run(&mut world, 1);
        let apart = feet(&world, one).distance(feet(&world, two));
        assert!(apart > 0.59, "{apart}");
    }
    // One that goes by takes nobody along.
    let mut world = self::world();
    let one = add(&mut world, at(0.0, 0.0, 0.0));
    let two = add(&mut world, at(-2.0, 0.0, 0.62));
    run(&mut world, 1);
    world.walk(two, Vec3::X * 5.0);
    run(&mut world, 60);
    assert!(feet(&world, two).x > 2.0);
    assert!(feet(&world, one).abs_diff_eq(Vec3::ZERO, 0.02));
}

/// A room of triangles as an imported map has: a bumpy floor, walls and a flight of steps.
fn add_mesh(world: &mut World) {
    let mut points = Vec::new();
    let mut faces = Vec::new();
    let mut quad = |a: Vec3, b: Vec3, c: Vec3, d: Vec3| {
        let first = points.len() as u32;
        points.extend([a, b, c, d].map(to_rapier));
        faces.extend([[first, first + 1, first + 2], [first, first + 2, first + 3]]);
    };
    let p = Vec3::new;
    let height = |x: i32, z: i32| 0.5 + 0.1 * ((x * 7 + z * 3).rem_euclid(5)) as f32;
    for x in -10..10 {
        for z in -10..10 {
            let corner = |x: i32, z: i32| p(x as f32, height(x, z), z as f32);
            quad(
                corner(x, z),
                corner(x, z + 1),
                corner(x + 1, z + 1),
                corner(x + 1, z),
            );
        }
    }
    for side in [-1.0, 1.0] {
        let s = 9.0 * side;
        quad(
            p(s, 0.0, -9.0),
            p(s, 0.0, 9.0),
            p(s, 4.0, 9.0),
            p(s, 4.0, -9.0),
        );
        quad(
            p(-9.0, 0.0, s),
            p(9.0, 0.0, s),
            p(9.0, 4.0, s),
            p(-9.0, 4.0, s),
        );
    }
    let flags =
        TriMeshFlags::FIX_INTERNAL_EDGES_TWO_SIDED | TriMeshFlags::DELETE_DEGENERATE_TRIANGLES;
    let shape = SharedShape::trimesh_with_flags(points, faces, flags).expect("a mesh");
    let id = world.ids.issue();
    let spec = SolidSpec {
        shape,
        offset: Vec3::ZERO,
        bounds: [p(-10.0, 0.0, -10.0), p(10.0, 4.0, 10.0)],
        is_box: false,
        friction: 0.6,
        restitution: 0.1,
        mass: None,
    };
    world.insert_solid(0, id, spec, at(0.0, 0.0, 0.0));
}

/// Runs, turns and jumps at random between walls of triangles and boxes, among crates.
fn wild(seed: u64) -> (Vec<u64>, u32) {
    let mut world = world();
    add_mesh(&mut world);
    for i in 0..6 {
        let x = -5.0 + 2.0 * i as f32;
        add_crate(&mut world, 0.4, 60.0, at(x, 2.0, 3.0));
        add_box(&mut world, Vec3::new(0.5, 0.6, 0.5), at(x, 1.0, -4.0));
    }
    let me = [(-1.0, 0.0), (0.0, 0.0), (1.0, 0.0)].map(|(x, z)| add(&mut world, at(x, 2.0, z)));
    let mut random = XorShift64Star::new(seed);
    let (mut hashes, mut stood) = (Vec::new(), 0);
    for step in 0..1800 {
        for id in me {
            if step % 20 == 0 {
                let (turn, speed) = (random.next_f32() * 6.3, random.next_f32() * 9.0);
                world.walk(id, Quat::from_rotation_y(turn) * Vec3::X * speed);
            }
            if random.next_f32() < 0.01 {
                world.jump(id, 1.2);
            }
        }
        run(&mut world, 1);
        for id in me {
            let feet = feet(&world, id);
            let inside = feet.x.abs().max(feet.z.abs()) < 8.75;
            assert!(inside && feet.y > 0.4, "{seed}, step {step}: {feet}");
            stood += u32::from(on_ground(&world, id));
        }
        let mut hasher = Fnv1a64::new();
        world.hash_characters(&mut hasher);
        hashes.push(hasher.finish());
    }
    (hashes, stood)
}

#[test]
fn triangles_hold_it_and_the_same_way_is_the_same_run() {
    for seed in 1..=6 {
        let (hashes, stood) = wild(seed);
        // Most of the time on its feet, of three times 1800 steps.
        assert!(stood > 2000, "{seed}: {stood}");
        assert_eq!(wild(seed).0, hashes);
        assert_ne!(hashes[0], hashes[1799]);
    }
}

#[test]
fn a_world_without_characters_hashes_nothing() {
    let mut world = world();
    let me = add(&mut world, at(0.0, 0.0, 0.0));
    assert!(world.remove_character(me) && !world.remove_character(me));
    assert!(!world.walk(me, Vec3::X) && !world.jump(me, 1.0));
    assert_eq!(world.physics.bodies.len(), 1);
    let mut hasher = Fnv1a64::new();
    world.hash_characters(&mut hasher);
    assert_eq!(hasher.finish(), Fnv1a64::new().finish());
}
