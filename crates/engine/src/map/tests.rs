use std::f32::consts::FRAC_PI_4;
use std::path::{Path, PathBuf};

use super::*;
use crate::asset_index::tests::Temp;
use crate::editor;
use crate::level::{self, Level};
use crate::object::Value;
use crate::scene::SceneApp;
use crate::sun::Sun;
use crate::{Error, Game, Program, Setup, Tick};

const MAP: &str = "models/map.glb";

fn sample() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/models/test_map.glb")
}

/// A triangle as a glTF file of its own, in a buffer inside it: (0,0,0), (0,0,1), (1,0,0),
/// which faces up. `nodes` is the text of its nodes, mesh 0 the triangle; `copies` of it
/// make mesh 1.
fn gltf(nodes: &str, copies: usize) -> String {
    let count = nodes.matches("\"name\"").count();
    let scene: Vec<String> = (0..count).map(|node| node.to_string()).collect();
    let part = r#"{"attributes": {"POSITION": 0}}"#;
    format!(
        r#"{{"asset": {{"version": "2.0"}}, "scene": 0, "scenes": [{{"nodes": [{scene}]}}],
"nodes": [{nodes}],
"meshes": [{{"primitives": [{part}]}}, {{"primitives": [{parts}]}}],
"buffers": [{{"byteLength": 36,
  "uri": "data:application/octet-stream;base64,AAAAAAAAAAAAAAAAAAAAAAAAAAAAAIA/AACAPwAAAAAAAAAA"}}],
"bufferViews": [{{"buffer": 0, "byteLength": 36}}],
"accessors": [{{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3"}}]}}"#,
        scene = scene.join(","),
        parts = vec![part; copies].join(","),
    )
}

/// A floor of one triangle, then `more`.
fn with_floor(more: &str) -> String {
    let comma = if more.is_empty() { "" } else { "," };
    gltf(
        &format!(r#"{{"name": "floor", "mesh": 0, "scale": [20, 1, 20]}}{comma}{more}"#),
        1,
    )
}

/// An editor on an empty level whose assets are in the folder.
struct Bench {
    temp: Temp,
    editor: Editor<Scene>,
    scene: Scene,
    sun: Sun,
}

impl Bench {
    fn new(name: &str) -> Self {
        let temp = Temp::new(&format!("map-{name}"));
        let mut scene = Scene::new();
        scene.set_assets(temp.roots().assets);
        let mut editor = Editor::default();
        editor.toggle();
        Self {
            temp,
            editor,
            scene,
            sun: Sun::default(),
        }
    }

    fn import(&mut self, path: &str) -> Result<Imported, String> {
        self.editor.import_map(&mut self.scene, path)
    }

    /// Writes the file and imports it.
    fn import_text(&mut self, text: &str) -> Result<Imported, String> {
        self.temp.write("assets/map.gltf", text.as_bytes());
        self.import("map.gltf")
    }

    fn level(&self) -> Level {
        editor::capture(&self.scene, self.sun)
    }

    fn zone(&self, name: &str) -> Zone {
        let zones = &self.scene.world().passive.zones;
        zones.named(name).expect(name).clone()
    }
}

fn close(a: Vec3, b: Vec3) {
    assert!(a.distance(b) < 1e-4, "{a} is not {b}");
}

fn forward(zone: &Zone) -> Vec3 {
    zone.pose.rotation * Vec3::X
}

#[test]
fn the_sample_becomes_a_level_in_one_step() {
    let mut bench = Bench::new("sample");
    let file = std::fs::read(sample()).expect("the sample");
    bench.temp.write("assets/models/map.glb", &file);
    let before = bench.level();
    let imported = bench.import(MAP).expect("a map");
    assert_eq!(imported.warnings, Vec::<String>::new());
    // Seven blocks and one that is only there to collide with; a wedge has 8 triangles.
    assert_eq!(
        imported.summary(),
        "3 start points, 2 zones, 92 triangles to collide with"
    );

    let level = bench.level();
    let [map] = &level.objects[..] else {
        panic!("one object: {:?}", level.objects);
    };
    // The bottom of the floor is on the ground; it is no floor itself, so nothing is raised.
    close(map.pose.position, Vec3::new(0.0, 0.2, 0.0));
    let names: Vec<&str> = level.zones.iter().map(|zone| zone.name.as_str()).collect();
    assert_eq!(names, ["spawn_1", "spawn_2", "spawn_3", "goal", "corner"]);
    assert_eq!(level.parents.len(), 5);
    assert!(level.parents.iter().all(|link| link.parent == map.name()));

    // The start points are where the empties are, turned as they are.
    for (name, at, facing) in [
        ("spawn_1", Vec3::new(-15.0, 0.2, 0.0), Vec3::X),
        ("spawn_2", Vec3::new(15.0, 0.2, 8.0), -Vec3::X),
        ("spawn_3", Vec3::new(3.0, 1.2, 0.0), -Vec3::Z),
    ] {
        let zone = bench.zone(name);
        close(zone.pose.position, at);
        close(forward(&zone), facing);
    }
    let goal = bench.zone("goal");
    close(goal.pose.position, Vec3::new(3.0, 2.2, 0.0));
    let ZoneShape::Box { half_extents } = goal.shape;
    close(half_extents, Vec3::new(1.5, 1.0, 1.5));
    assert!(goal.contains(Vec3::new(3.0, 2.2, 2.0)));
    assert!(!goal.contains(Vec3::new(4.4, 2.2, 1.4)));
    // What of a zone is below the ground is cut off.
    let corner = bench.zone("corner");
    close(corner.pose.position, Vec3::new(-15.0, 1.1, -15.0));
    let ZoneShape::Box { half_extents } = corner.shape;
    close(half_extents, Vec3::new(3.0, 1.1, 3.0));

    // It is what the file says after a save and a load too.
    let text = level.to_json().expect("written");
    let read = Level::from_json(&text, bench.scene.catalog()).expect("read");
    assert_eq!(read, level);

    bench.editor.undo(&mut bench.scene, &mut bench.sun);
    assert_eq!(bench.level(), before);
    assert!(!bench.editor.can_undo());
    bench.editor.redo(&mut bench.scene, &mut bench.sun);
    assert_eq!(bench.level(), level);
}

#[test]
fn only_what_is_called_col_collides_and_it_is_not_seen() {
    let mut bench = Bench::new("col");
    let file = std::fs::read(sample()).expect("the sample");
    bench.temp.write("assets/models/map.glb", &file);
    bench.import(MAP).expect("a map");
    let ray = |scene: &Scene, y: f32| {
        let hit = scene.ray(Vec3::new(0.0, y, 5.0), Vec3::X, 50.0, None);
        hit.map(|hit| (hit.distance * 100.0).round() / 100.0)
    };
    assert_eq!(ray(&bench.scene, 2.0), Some(19.5));
    // Above the walls there is only a mesh that is not seen.
    assert_eq!(ray(&bench.scene, 6.0), Some(19.5));
    assert_eq!(ray(&bench.scene, 8.0), None);
    let geometry = bench.scene.library.geometry(MAP).expect("read");
    let seen: usize = geometry.parts.iter().map(|p| p.indices.len() / 3).sum();
    assert_eq!(seen, 80);
    assert_eq!(geometry.bounds[1].y, 3.0);

    // Without any of these the whole model collides, as ever.
    bench
        .import_text(&with_floor(""))
        .expect("a map without names");
    let hit = bench.scene.ray(
        Vec3::new(2.0, 9.0, 2.0),
        -Vec3::Y,
        8.99,
        bench.scene.map_of(MAP),
    );
    assert!((hit.expect("the floor").distance - 8.97).abs() < 1e-3);
}

#[test]
fn a_file_that_changed_replaces_the_map_and_what_is_of_it() {
    let mut bench = Bench::new("again");
    let empties = r#"{"name": "Spawn_1", "translation": [2, 0, 3]},
        {"name": "zone_a", "translation": [5, 1, 5]}, {"name": "ZONE_b", "translation": [6, 1, 6]}"#;
    bench.import_text(&with_floor(empties)).expect("a map");
    let map = bench.scene.map_of("map.gltf").expect("there");
    // A thing of the level's own, and one that was put under a zone of the map.
    let spawn = editor::Spawn {
        at: Vec3::new(30.0, 0.0, 30.0),
        facing: Vec3::X,
    };
    bench.editor.add_zone(&mut bench.scene, spawn);
    bench.editor.add(&mut bench.scene, 0, spawn);
    let wall = bench.scene.object("wall 1").expect("there");
    let zones = &bench.scene.world().passive.zones;
    let a = zones.id_of("a").expect("there");
    assert!(bench.editor.set_parent(&mut bench.scene, &[wall], Some(a)));
    // The map stands elsewhere and is twice as large.
    let pose = Pose {
        position: Vec3::new(10.0, LIFT, 0.0),
        rotation: Quat::from_rotation_y(FRAC_PI_4 * 2.0),
    };
    bench.editor.select(None);
    bench
        .editor
        .step(&mut bench.scene, |scene| scene.place(map, pose));
    bench.editor.choose(
        &mut bench.scene,
        map,
        model_object::SCALE,
        Value::Integer(200),
    );

    let changed = r#"{"name": "spawn_1", "translation": [2, 0, 3]}, {"name": "spawn_2"},
        {"name": "zone_a", "translation": [4, 2, 0]}"#;
    let imported = bench.import_text(&with_floor(changed)).expect("a map");
    assert_eq!(imported.gone, ["b"]);
    assert!(imported.summary().contains("no longer there: b"));
    assert_eq!(bench.scene.map_of("map.gltf"), Some(map));
    assert_eq!(bench.level().objects.len(), 2);
    let names: Vec<String> = bench.level().zones.into_iter().map(|z| z.name).collect();
    assert_eq!(names, ["spawn_1", "a", "zone", "spawn_2"]);
    // A quarter turn takes +x to -z and +z to +x.
    close(
        bench.zone("spawn_1").pose.position,
        Vec3::new(16.0, LIFT, -4.0),
    );
    close(forward(&bench.zone("spawn_1")), -Vec3::Z);
    close(
        bench.zone("a").pose.position,
        Vec3::new(10.0, 4.0 + LIFT, -8.0),
    );
    let passive = &bench.scene.world().passive;
    assert_eq!(passive.parents.get(wall), Some(a));
    assert_eq!(passive.parents.get(a), Some(map));
}

#[test]
fn a_map_that_cannot_be_used_says_why_and_changes_nothing() {
    let mut bench = Bench::new("refused");
    let many = MAX_MESH_TRIANGLES + 1;
    let zones: Vec<String> = (0..=MAX_ZONES)
        .map(|number| format!(r#"{{"name": "zone_{number}"}}"#))
        .collect();
    let cases = [
        ("{".to_string(), "broken model"),
        (gltf(r#"{"name": "spawn_1"}"#, 1), "no triangles"),
        (
            gltf(r#"{"name": "col_a", "mesh": 0}"#, 1),
            "nothing is left to see",
        ),
        (
            gltf(r#"{"name": "all", "mesh": 1}"#, many),
            "no `col_...` meshes",
        ),
        (
            gltf(
                r#"{"name": "a", "mesh": 0}, {"name": "col_a", "mesh": 1}"#,
                many,
            ),
            "make them simpler",
        ),
        (
            gltf(r#"{"name": "a", "mesh": 0, "translation": [150, 0, 0]}"#, 1),
            "reaches 151 m",
        ),
        (
            with_floor(r#"{"name": "col_a", "mesh": 0, "scale": [1e30, 1, 1]}"#),
            "a `col_...` mesh reaches",
        ),
        (
            with_floor(r#"{"name": "col_a", "mesh": 0, "scale": [0, 1, 1]}"#),
            "no triangle has an area",
        ),
        (with_floor(&zones.join(",")), "a level holds 64"),
    ];
    let before = bench.level();
    for (text, part) in cases {
        let error = bench.import_text(&text).expect_err(part);
        assert!(error.contains(part), "{part}: {error}");
        assert_eq!(bench.level(), before, "{part}");
        assert!(!bench.editor.can_undo(), "{part}");
    }
    for path in ["none.glb", "../map.gltf", "map.txt"] {
        assert!(bench.import(path).is_err(), "{path}");
    }

    // A zone of the level's own is not taken over.
    let spawn = editor::Spawn {
        at: Vec3::ZERO,
        facing: Vec3::X,
    };
    bench.editor.add_zone(&mut bench.scene, spawn);
    let before = bench.level();
    let text = with_floor(r#"{"name": "zone_zone"}"#);
    let error = bench.import_text(&text).expect_err("two of one name");
    assert!(error.contains("already has a zone \"zone\""), "{error}");
    assert_eq!(bench.level(), before);
    bench.editor.toggle();
    assert!(bench.import_text(&with_floor("")).is_err());
}

#[test]
fn a_wrong_name_or_place_is_left_out_with_a_line_that_says_so() {
    let mut bench = Bench::new("notes");
    let text = with_floor(
        r#"{"name": "spawn_1.001"}, {"name": "spawn_0"}, {"name": "spawn_"}, {"name": "spawn_+4"},
        {"name": "spawn_99999999999"}, {"name": "spawn_2"}, {"name": "spawn_02"},
        {"name": "spawn_3", "mesh": 0}, {"name": "zone_"},
        {"name": "zone_flat", "scale": [1, 0, 1]}, {"name": "zone_thin", "scale": [1, 0.001, 1]},
        {"name": "zone_far", "translation": [99, 0, 0]}, {"name": "zone_high", "translation": [0, 25, 0]},
        {"name": "zone_low", "translation": [0, -3, 0]}, {"name": "zone_spawn_2"},
        {"name": "zone_mirrored", "scale": [-1, 1, 1]}"#,
    );
    let imported = bench.import_text(&text).expect("a map");
    let names: Vec<String> = bench.level().zones.into_iter().map(|z| z.name).collect();
    assert_eq!(names, ["spawn_2", "mirrored"]);
    let lines = &imported.warnings;
    for (called, why) in [
        ("`spawn_1.001`", "a number"),
        ("`spawn_0`", "a number"),
        ("`spawn_`", "a number"),
        ("`spawn_+4`", "a number"),
        ("`spawn_99999999999`", "a number"),
        ("`spawn_02`", "already is a start point 2"),
        ("`spawn_3`", "Add > Empty"),
        ("`spawn_1`", "without a gap"),
        ("`zone_`", "1 to 64"),
        ("`zone_flat`", "zero"),
        ("`zone_thin`", "2.00 x 2.00 x 0.00 m"),
        ("`zone_far`", "96 m"),
        ("`zone_high`", "20 m"),
        ("`zone_low`", "below the ground"),
        ("`zone_spawn_2`", "has that name"),
    ] {
        let found = lines.iter().any(|l| l.contains(called) && l.contains(why));
        assert!(found, "{called} {why}: {lines:#?}");
    }
    assert_eq!(lines.len(), 15, "{lines:#?}");

    // Without a start point one is asked for.
    let imported = bench.import_text(&with_floor("")).expect("a map");
    assert!(imported.warnings[0].contains("`spawn_1`"));
}

#[test]
fn tilted_and_skewed_zones_stay_above_the_ground_and_are_said() {
    let mut bench = Bench::new("tilted");
    let half = (FRAC_PI_4 / 2.0).sin_cos();
    let tilt = format!("[0, 0, {}, {}]", half.0, half.1);
    // The child of a parent that is longer one way is skewed.
    let text = with_floor(&format!(
        r#"{{"name": "zone_a", "translation": [0, 5, 0], "rotation": {tilt}}},
        {{"name": "zone_b", "translation": [0, 1, 0], "rotation": {tilt}}},
        {{"name": "parent", "translation": [0, 8, 0], "scale": [3, 1, 1], "children": [5]}},
        {{"name": "zone_c", "rotation": {tilt}}}"#
    ))
    // The child is no root.
    .replace("[0,1,2,3,4]", "[0,1,2,3]")
    .replace("\"children\": [5]", "\"children\": [4]");
    let imported = bench.import_text(&text).expect("a map");
    let a = bench.zone("a");
    close(a.pose.position, Vec3::new(0.0, 5.0 + LIFT, 0.0));
    close(forward(&a), Vec3::new(1.0, 1.0, 0.0).normalize());
    let b = bench.zone("b");
    close(b.pose.position, Vec3::new(0.0, 2.0_f32.sqrt(), 0.0));
    let said = |called: &str, why: &str| {
        let mut lines = imported.warnings.iter();
        assert!(lines.any(|line| line.contains(called) && line.contains(why)));
    };
    said("`zone_b`", "raised by 0.38 m");
    said("`zone_c`", "skews");
    // Every pose is one that a level file may have.
    let text = bench.level().to_json().expect("written");
    let read = Level::from_json(&text, bench.scene.catalog()).expect("read");
    assert_eq!(read.zones.len(), 3);
}

#[test]
fn things_on_a_map_are_clicked_and_dragged_as_if_it_were_not_there() {
    use crate::editor::gizmo::{Camera, GizmoView};
    let mut bench = Bench::new("clicks");
    let file = std::fs::read(sample()).expect("the sample");
    bench.temp.write("assets/models/map.glb", &file);
    bench.import(MAP).expect("a map");
    let map = bench.scene.map_of(MAP).expect("there");
    let spawn = editor::Spawn {
        at: Vec3::new(-8.0, 0.0, 8.0),
        facing: Vec3::X,
    };
    bench.editor.add(&mut bench.scene, 1, spawn);
    let pillar = bench.scene.object("pillar 1").expect("there");
    bench.editor.set_gizmo_view(GizmoView {
        shown: true,
        snap: false,
        scale: 1.0,
    });
    bench.editor.select(None);
    // From inside the box of the map.
    let camera = Camera {
        eye: Vec3::new(-14.0, 2.5, 14.0),
        target: Vec3::new(-8.0, 1.5, 8.0),
        fov_y: 1.0,
        size: (1280.0, 720.0),
    };
    let middle = (640.0, 360.0);
    let click = |bench: &mut Bench, camera: &Camera, at: (f64, f64)| {
        let grabbed = bench.editor.press_view(&bench.scene, camera, at);
        bench.editor.release(Some(at));
        (grabbed, bench.editor.selected())
    };
    assert_eq!(click(&mut bench, &camera, middle), (true, Some(pillar)));
    bench.editor.select(None);
    // A zone by its edge: the lower near edge of the zone in the corner.
    let corner = bench.scene.world().passive.zones.id_of("corner");
    let above = Camera {
        eye: Vec3::new(-15.0, 15.0, -6.0),
        target: Vec3::new(-15.0, 0.0, -12.0),
        ..camera
    };
    let [x, y] = above.project(Vec3::new(-15.0, 0.0, -12.0)).expect("seen");
    let edge = (f64::from(x), f64::from(y));
    assert_eq!(click(&mut bench, &above, edge), (true, corner));
    // The map itself where there is nothing else, and not by a drag.
    bench.editor.select(None);
    let empty = (100.0, 700.0);
    assert_eq!(click(&mut bench, &camera, empty), (true, Some(map)));
    bench.editor.select(None);
    let before = bench.level();
    bench
        .editor
        .press_view_adding(&bench.scene, &camera, empty, true);
    let to = (900.0, 100.0);
    bench.editor.drag_view(&mut bench.scene, &camera, to);
    bench.editor.release(Some(to));
    assert_eq!(bench.level(), before);
    // The box took what is in it, but not what is around it.
    assert_eq!(bench.editor.selection(), [pillar]);
}

/// Asks for the start points and zones as a game does, and lets a crate fall on what is
/// not seen.
struct Rules {
    starts: Vec<Pose>,
    crate_at: Option<ObjectId>,
    height: f32,
    entered: Vec<String>,
}

impl Game for Rules {
    fn load(&mut self, cx: &mut Setup) -> Result<(), Error> {
        cx.level("map")
    }

    fn start(&mut self, cx: &mut Tick) {
        let zones = (1..).map_while(|number| cx.zone(&format!("spawn_{number}")));
        self.starts = zones.filter_map(|zone| cx.pose(zone)).collect();
        let spawn = crate::ModelSpawn {
            pose: Pose {
                position: self.starts[2].position + Vec3::Y * 1.5,
                rotation: self.starts[2].rotation,
            },
            scale: 1.0,
            collider: crate::ColliderKind::Box,
            movable: true,
        };
        self.crate_at = cx.spawn("models/crate.glb", spawn).ok();
    }

    fn event(&mut self, _cx: &mut Tick, event: crate::Event) {
        if let crate::Event::ZoneEntered { zone, .. } = event {
            self.entered.push(format!("{zone:?}"));
        }
    }

    fn tick(&mut self, cx: &mut Tick) {
        let pose = self.crate_at.and_then(|id| cx.pose(id));
        self.height = pose.map_or(0.0, |pose| pose.position.y);
    }
}

#[test]
fn a_game_starts_at_the_start_points_and_stands_on_the_map() {
    let mut bench = Bench::new("game");
    let file = std::fs::read(sample()).expect("the sample");
    bench.temp.write("assets/models/map.glb", &file);
    let crate_file = sample().with_file_name("crate.glb");
    let crate_file = std::fs::read(crate_file).expect("the crate");
    bench.temp.write("assets/models/crate.glb", &crate_file);
    bench.import(MAP).expect("a map");
    let folder = bench.temp.0.join("scenes");
    let path = level::path_in(&folder, "map");
    level::save_file(&path, &bench.level(), bench.scene.catalog()).expect("saved");
    let run = || {
        let program = Program::new("map")
            .assets(bench.temp.0.join("assets"))
            .levels(folder.clone());
        let rules = Rules {
            starts: Vec::new(),
            crate_at: None,
            height: 0.0,
            entered: Vec::new(),
        };
        let mut game = program.headless(rules).expect("it loads");
        game.steps(180);
        let rules = game.game();
        assert_eq!(rules.starts.len(), 3);
        close(rules.starts[0].position, Vec3::new(-15.0, 0.2, 0.0));
        // On the platform, which is 1 m above the floor.
        assert!((rules.height - 1.7).abs() < 0.02, "{}", rules.height);
        assert_eq!(rules.entered.len(), 1, "{:?}", rules.entered);
        game.state_hash()
    };
    assert_eq!(run(), run());
}

#[test]
fn a_map_dropped_or_chosen_goes_to_its_own_place_and_names_the_level() {
    let temp = Temp::new("map-app");
    temp.write(
        "assets/models/arena.glb",
        &std::fs::read(sample()).expect("the sample"),
    );
    let folders = crate::assets::Folders {
        assets: temp.roots().assets,
        scenes: temp.roots().scenes,
        ..Default::default()
    };
    let mut app = SceneApp::new(&folders);
    let mut answers = vec![
        crate::scene::AfterUpdate::ImportMap("models/none.glb".to_string()),
        crate::scene::AfterUpdate::ImportMap("models/arena.glb".to_string()),
    ];
    app.on_update(move || Ok(answers.pop().unwrap_or(crate::scene::AfterUpdate::Stay)));
    let update = |app: &mut SceneApp| {
        crate::app::App::update(app, &crate::input::Input::default(), 0.0);
        let (message, name) = app.file_panel();
        (message.expect("said"), name)
    };
    let (message, name) = update(&mut app);
    assert!(!message.error, "{}", message.text);
    assert!(
        message
            .text
            .starts_with("map arena.glb is in the level: 3 start")
    );
    assert_eq!(name, "arena");
    let pose = app
        .scene()
        .object("model 1")
        .and_then(|id| app.scene().pose(id));
    close(pose.expect("the map").position, Vec3::new(0.0, 0.2, 0.0));
    let (message, _) = update(&mut app);
    assert!(message.error && message.text.contains("none.glb"));
}

fn first_person() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/first-person")
}

/// `UPDATE_ARENA=1` writes the level anew, after `arena.glb` was made anew.
#[test]
fn the_arena_of_the_sample_is_what_an_import_gives() {
    for name in ["first-person", "shooter"] {
        arena_of(
            &Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../examples")
                .join(name),
        );
    }
}

fn arena_of(project: &Path) {
    let own = project.join("assets/models/arena.glb");
    let source = sample().with_file_name("arena.glb");
    let level = level::path_in(&project.join("levels"), "arena");
    let file = std::fs::read(source).expect("the arena");
    let update = std::env::var_os("UPDATE_ARENA").is_some();
    if update {
        std::fs::write(&own, &file).expect("written");
    }
    assert!(
        std::fs::read(&own).expect("the copy") == file,
        "UPDATE_ARENA=1"
    );
    let mut bench = Bench::new("arena");
    bench.temp.write("assets/models/arena.glb", &file);
    let imported = bench.import("models/arena.glb").expect("a map");
    assert_eq!(imported.warnings, Vec::<String>::new());
    let catalog = bench.scene.catalog();
    if update {
        level::save_file(&level, &bench.level(), catalog).expect("written");
    }
    let written = level::load_file(&level, catalog).expect("the level");
    assert!(written == bench.level(), "UPDATE_ARENA=1");
}

/// The arena with a character at a start point, as the sample has it.
fn arena(start: &str) -> (Scene, ObjectId) {
    let mut scene = Scene::new();
    scene.set_assets(Some(first_person().join("assets")));
    let path = level::path_in(&first_person().join("levels"), "arena");
    scene.load(&level::load_file(&path, scene.catalog()).expect("the level"));
    let zones = &scene.world().passive.zones;
    let at = zones.named(start).expect("a start point").pose.position;
    let spawn = crate::CharacterSpawn::at(at);
    let me = scene.spawn_character(None, &spawn).expect("spawned");
    scene.advance();
    assert!(scene.on_ground(me));
    (scene, me)
}

/// Walks to a point as seen from above; whether it got there in the time.
fn walk_to(scene: &mut Scene, me: ObjectId, x: f32, z: f32, speed: f32) -> bool {
    for _ in 0..1200 {
        let feet = scene.pose(me).expect("it is there").position;
        let way = Vec3::new(x - feet.x, 0.0, z - feet.z);
        if way.length() < 0.1 {
            return true;
        }
        assert!(scene.walk(me, way.normalize() * speed));
        scene.advance();
    }
    false
}

#[test]
fn a_character_goes_through_a_door_and_up_the_stairs_of_the_arena() {
    for speed in [1.5, 4.0, 7.2] {
        let (mut scene, me) = arena("spawn_1");
        // Round the wall at the start, to the door of the building and out again.
        for (x, z) in [
            (-17.5, 8.0),
            (-12.2, 6.0),
            (-12.2, -9.0),
            (-12.2, -5.5),
            (-15.3, -6.0),
        ] {
            let there = walk_to(&mut scene, me, x, z, speed);
            let feet = scene.pose(me).expect("it is there").position;
            assert!(there, "{speed}: {feet} on the way to {x} {z}");
            assert!((feet.y - 0.03).abs() < 0.1, "{speed}: {feet}");
        }
        // Up the stairs, whose collision is a ramp, onto the roof and down again.
        for (x, z, height) in [
            (-15.3, -13.2, 3.2),
            (-10.0, -13.2, 3.2),
            (-15.3, -13.2, 3.2),
            (-15.3, -5.5, 0.03),
        ] {
            let there = walk_to(&mut scene, me, x, z, speed);
            let feet = scene.pose(me).expect("it is there").position;
            assert!(there, "{speed}: {feet} on the way to {x} {z}");
            assert!((feet.y - height).abs() < 0.35, "{speed}: {feet}");
            assert!(scene.on_ground(me), "{speed}: {feet}");
        }
    }
}

/// Runs and jumps at random all over the arena: never into the floor or out of the walls,
/// and never stuck for good.
#[test]
fn nobody_falls_out_of_the_arena() {
    let mut random = crate::random::XorShift64Star::new(7);
    let (mut lowest, mut highest, mut widest) = (f32::MAX, 0.0_f32, 0.0_f32);
    for start in ["spawn_1", "spawn_2"] {
        let (mut scene, me) = arena(start);
        let mut seen = std::collections::BTreeSet::new();
        for step in 0..36_000 {
            if step % 45 == 0 {
                let turn = Quat::from_rotation_y(random.next_f32() * std::f32::consts::TAU);
                assert!(scene.walk(me, turn * Vec3::X * (2.0 + 7.0 * random.next_f32())));
            }
            if random.next_f32() < 0.02 {
                scene.jump(me, 1.1);
            }
            scene.advance();
            let feet = scene.pose(me).expect("it is there").position;
            lowest = lowest.min(feet.y);
            highest = highest.max(feet.y);
            widest = widest.max(feet.x.abs().max(feet.z.abs()));
            seen.insert((feet.x.round() as i32, feet.z.round() as i32));
        }
        println!("{start}: {} places", seen.len());
        assert!(seen.len() > 200, "{start}: {} places", seen.len());
    }
    println!("from {lowest} to {highest} high, {widest} from the middle");
    assert!(lowest > 0.0, "{lowest}");
    assert!(widest < 20.0 - 0.29, "{widest}");
}
