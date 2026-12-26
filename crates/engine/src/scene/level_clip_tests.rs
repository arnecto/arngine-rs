//! The clip that a level loops on a model (`docs/PLAN_ANIMATION.md`, step A6).

use std::path::{Path, PathBuf};

use glam::Vec3;

use super::*;
use crate::game::{AnimationLayer, AnimationPlay};
use crate::level::Level;
use crate::sun::Sun;

const SOLDIER: &str = "models/soldier_rigged.glb";

fn assets() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

/// A scene with one model of `file`, without a clip.
fn with_model(assets: PathBuf, file: &str) -> (Scene, ObjectId) {
    let mut scene = Scene::new();
    scene.set_assets(Some(assets));
    let model = scene.library.model_ref(file).expect("it loads");
    let id = scene.add_model(model, Vec3::ZERO).expect("there is room");
    (scene, id)
}

fn level(scene: &Scene) -> Level {
    Level {
        objects: scene.capture(),
        sun: Sun::default(),
        ..Level::default()
    }
}

fn text(scene: &Scene) -> String {
    level(scene).to_json().expect("written")
}

fn playing(scene: &Scene, id: ObjectId) -> Option<(String, f32)> {
    let state = scene.animation(id, AnimationLayer::Lower)?;
    Some((state.clip.to_string(), state.time))
}

fn steps(scene: &mut Scene, count: u32) {
    for _ in 0..count {
        scene.advance();
    }
}

#[test]
fn a_level_keeps_the_clip_and_one_without_is_written_as_before() {
    let (mut scene, id) = with_model(assets(), SOLDIER);
    let plain = text(&scene);
    assert!(!plain.contains("animation"), "{plain}");

    assert!(scene.set_animation(id, Some("walk")));
    let kept = text(&scene);
    assert!(kept.contains("\"animation\": \"walk\""), "{kept}");
    assert_eq!(
        kept.replace(",\n        \"animation\": \"walk\"", ""),
        plain
    );
    let read = Level::from_json(&kept, scene.catalog()).expect("read");
    assert_eq!(read, level(&scene));
    assert_eq!(read.to_json().expect("written"), kept);

    assert!(!scene.set_animation(id, Some("walk")), "no change");
    assert!(!scene.set_animation(id, Some("")), "no name");
    assert!(scene.set_animation(id, None));
    assert_eq!(text(&scene), plain);
}

#[test]
fn a_clip_is_a_line_of_text_and_only_a_model_has_one() {
    let (mut scene, id) = with_model(assets(), SOLDIER);
    assert!(scene.set_animation(id, Some("walk")));
    let good = text(&scene);
    for bad in ["7", "\"\"", "\"a\\nb\""] {
        let broken = good.replace("\"walk\"", bad);
        assert!(Level::from_json(&broken, scene.catalog()).is_err(), "{bad}");
    }
    let wall = r#"{"version": 3, "objects": [{"kind": "wall", "number": 1,
        "position": [0, 1, 0], "rotation": [0, 0, 0, 1],
        "properties": {"animation": "walk"}}]}"#;
    let error = Level::from_json(wall, scene.catalog()).expect_err("a wall has none");
    assert!(error.to_string().contains("no property"), "{error}");
}

#[test]
fn the_clip_loops_from_the_start_and_is_part_of_the_state() {
    let (mut scene, id) = with_model(assets(), SOLDIER);
    let still = scene.state_hash();
    scene.set_animation(id, Some("walk"));
    let start = scene.state_hash();
    assert_ne!(start, still);
    assert_eq!(playing(&scene, id), Some(("walk".to_string(), 0.0)));

    let saved = level(&scene);
    let run = |scene: &mut Scene| {
        scene.load(&saved);
        let id = scene.object("model 1").expect("loaded");
        let mut hashes = vec![scene.state_hash()];
        for _ in 0..90 {
            scene.advance();
            hashes.push(scene.state_hash());
        }
        (id, hashes)
    };
    let (id, first) = run(&mut scene);
    // `walk` is 1 s long: after 1.5 s it is at its half.
    let (_, time) = playing(&scene, id).expect("it loops");
    assert!((time - 0.5).abs() < 1e-3, "{time}");
    let (_, second) = run(&mut scene);
    assert_eq!(first, second);
    assert_eq!(first[0], start);
    scene.reset();
    assert_eq!(scene.state_hash(), start);
}

#[test]
fn a_game_overrides_the_clip_until_the_level_begins_again() {
    let (mut scene, id) = with_model(assets(), SOLDIER);
    scene.set_animation(id, Some("walk"));
    steps(&mut scene, 6);

    // What the level plays is no reason to build the world anew.
    let built = scene.restarts();
    scene.drop_runtime();
    assert_eq!(scene.restarts(), built);

    let play = AnimationPlay {
        fade: 0.0,
        ..AnimationPlay::default()
    };
    scene
        .play_animation(id, "run", &play)
        .expect("there is one");
    assert_eq!(playing(&scene, id), Some(("run".to_string(), 0.0)));
    scene.reset();
    assert_eq!(playing(&scene, id), Some(("walk".to_string(), 0.0)));

    assert!(scene.stop_animation(id, AnimationLayer::Lower, 0.0));
    assert_eq!(playing(&scene, id), None);
    scene.drop_runtime();
    assert_eq!(playing(&scene, id), Some(("walk".to_string(), 0.0)));
}

#[test]
fn a_clip_that_the_file_has_not_leaves_the_model_still() {
    for (file, clip) in [(SOLDIER, "dance"), ("models/crate.glb", "walk")] {
        let (mut scene, id) = with_model(assets(), file);
        let still = scene.state_hash();
        assert!(scene.set_animation(id, Some(clip)));
        assert_eq!(playing(&scene, id), None);
        steps(&mut scene, 3);
        assert_eq!(scene.state_hash(), still);
        // The level keeps what it says.
        assert!(text(&scene).contains(clip));
    }
}

#[cfg(feature = "editor")]
mod editor {
    use std::fs;

    use super::*;
    use crate::editor::Editor;

    fn editing() -> (Editor<Scene>, Scene, ObjectId) {
        let (scene, id) = with_model(assets(), SOLDIER);
        let mut editor = Editor::default();
        editor.toggle();
        (editor, scene, id)
    }

    fn clip_of(scene: &Scene, id: ObjectId) -> Option<String> {
        let model = scene.layout().models().iter().find(|o| o.id == id)?;
        let model = model.object.values.model()?;
        model.animation.as_deref().map(str::to_string)
    }

    #[test]
    fn a_chosen_clip_is_undone_copied_and_kept_by_other_changes() {
        let (mut editor, mut scene, id) = editing();
        let mut sun = Sun::default();
        editor.choose_animation(&mut scene, id, Some("aim"));
        editor.choose_animation(&mut scene, id, Some("walk"));
        editor.undo(&mut scene, &mut sun);
        assert_eq!(clip_of(&scene, id).as_deref(), Some("aim"));
        assert_eq!(playing(&scene, id).map(|p| p.0).as_deref(), Some("aim"));
        editor.redo(&mut scene, &mut sun);
        assert_eq!(playing(&scene, id).map(|p| p.0).as_deref(), Some("walk"));

        editor.select(Some(id));
        editor.duplicate(&mut scene);
        let copy = editor.selected().expect("the copy");
        assert_ne!(copy, id);
        assert_eq!(clip_of(&scene, copy).as_deref(), Some("walk"));
        assert_eq!(playing(&scene, copy).map(|p| p.0).as_deref(), Some("walk"));
        editor.choose(&mut scene, copy, "scale", Value::Integer(150));
        assert_eq!(clip_of(&scene, copy).as_deref(), Some("walk"));
        assert_eq!(playing(&scene, copy).map(|p| p.0).as_deref(), Some("walk"));
        editor.delete(&mut scene);
        assert_eq!(playing(&scene, copy), None);

        // Enter runs the level with its clips at their beginning.
        scene.advance();
        editor.start(&mut scene);
        assert_eq!(playing(&scene, id), Some(("walk".to_string(), 0.0)));
    }

    #[test]
    fn the_choices_are_the_clips_of_the_file() {
        let (_, mut scene, id) = editing();
        let clips = scene.clips(id).expect("bones");
        assert_eq!(clips.current, None);
        assert_eq!(clips.names.len(), 7);
        assert!(clips.names.iter().any(|name| name == "walk"));
        let (mut scene, id) = with_model(assets(), "models/crate.glb");
        assert!(scene.clips(id).is_none());
        // What it has is shown, so that it can be taken away.
        scene.set_animation(id, Some("walk"));
        let clips = scene.clips(id).expect("it has one");
        assert!(clips.names.is_empty());
    }

    #[test]
    fn the_preview_moves_and_changes_nothing_of_the_run() {
        let (_, mut scene, id) = editing();
        scene.set_animation(id, Some("walk"));
        let hash = scene.state_hash();
        let time = |scene: &Scene| scene.preview.animations.playing(id, AnimationLayer::Lower);
        for _ in 0..30 {
            scene.step_preview(1.0 / 60.0);
        }
        let (_, at) = time(&scene).expect("it loops");
        assert!(at > 0.4, "{at}");
        assert_eq!(scene.state_hash(), hash);
        // Moving the object does not begin it anew.
        let pose = scene.pose(id).expect("there");
        scene.place(
            id,
            Pose {
                position: Vec3::new(2.0, pose.position.y, 0.0),
                ..pose
            },
        );
        scene.step_preview(1.0 / 60.0);
        assert!(time(&scene).expect("it loops").1 > at);
        scene.set_animation(id, None);
        scene.step_preview(1.0 / 60.0);
        assert_eq!(time(&scene), None);
    }

    #[test]
    fn a_changed_file_is_read_again_and_a_broken_one_does_no_harm() {
        let name = format!("arngine-level-clip-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        fs::create_dir_all(dir.join("models")).expect("made");
        let file = dir.join("models/who.glb");
        let soldier = fs::read(assets().join(SOLDIER)).expect("read");
        fs::write(&file, &soldier).expect("written");
        let (mut scene, id) = with_model(dir.clone(), "models/who.glb");
        scene.set_animation(id, Some("walk"));
        steps(&mut scene, 6);

        let crate_file = fs::read(assets().join("models/crate.glb")).expect("read");
        for (bytes, plays) in [
            (crate_file.as_slice(), false),
            (b"no model", false),
            (&soldier[..soldier.len() / 2], false),
            (soldier.as_slice(), true),
        ] {
            fs::write(&file, bytes).expect("written");
            scene.step_preview(2.0);
            assert_eq!(playing(&scene, id).is_some(), plays);
            steps(&mut scene, 3);
        }
        assert!(scene.clips(id).is_some());
        let _ = fs::remove_dir_all(dir);
    }
}
