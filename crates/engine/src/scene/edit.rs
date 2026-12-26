//! `Scene` in the editor (`editor::EditScene`): the list of its objects, and the editor's
//! calls passed on to the scene's own methods.

use glam::Vec3;

use super::{Layout, Scene, SceneObject};
use crate::base::Pose;
use crate::editor::{Clips, EditScene, Name, ObjectView, Spawn};
use crate::level::LevelObject;
use crate::model_object;
use crate::object::{Catalog, ModelRef, Value};
use crate::world::{ObjectId, World};

/// The least width of a model that stands around other objects (m).
const AROUND: f32 = 10.0;

impl Scene {
    /// How the editor sees an object. `None` for one without a body, which `add` and
    /// `load` leave out.
    fn view<'a>(&'a self, object: &'a SceneObject) -> Option<ObjectView<'a>> {
        let SceneObject { id, object } = object;
        let kind = object.kind;
        Some(ObjectView {
            id: *id,
            name: Name::Numbered((kind.called)(&object.values), object.number),
            group: self.catalog.groups.get(kind.group)?,
            turns: kind.turns,
            sections: kind.sections,
            // What has moved is not where the layout has it.
            pose: self.pose(*id)?,
            bounds: (kind.bounds)(&object.values),
        })
    }
}

impl EditScene for Scene {
    type Layout = Layout;

    fn catalog(&self) -> &'static Catalog {
        self.catalog()
    }

    fn world(&self) -> &World {
        self.world()
    }

    fn world_mut(&mut self) -> &mut World {
        &mut self.world
    }

    fn layout(&self) -> &Layout {
        self.layout()
    }

    fn set_layout(&mut self, layout: &Layout) {
        self.set_layout(layout);
    }

    fn objects(&self) -> impl Iterator<Item = ObjectView<'_>> {
        self.layout.all().filter_map(|object| self.view(object))
    }

    fn value(&self, id: ObjectId, property: &str) -> Option<Value> {
        self.value(id, property)
    }

    fn set_value(&mut self, id: ObjectId, property: &str, value: Value) {
        self.set_value(id, property, value);
    }

    fn clips(&mut self, id: ObjectId) -> Option<Clips> {
        self.clips(id)
    }

    fn set_animation(&mut self, id: ObjectId, clip: Option<&str>) {
        self.set_animation(id, clip);
    }

    fn place(&mut self, id: ObjectId, pose: Pose) {
        self.place(id, pose);
    }

    fn add(&mut self, addition: usize, spawn: Spawn) -> Option<ObjectId> {
        self.add(addition, spawn.at, spawn.facing)
    }

    fn add_model(&mut self, model: ModelRef, at: Vec3) -> Option<ObjectId> {
        self.add_model(model, at)
    }

    /// A still model with a mesh collider and wide sides.
    fn is_around(&self, id: ObjectId) -> bool {
        let object = self.layout.models().iter().find(|object| object.id == id);
        object.is_some_and(|object| {
            let values = &object.object.values;
            let [low, high] = (object.object.kind.bounds)(values);
            let size = high - low;
            values.choice(model_object::COLLIDER) == 2
                && values.choice(model_object::MOTION) == 0
                && size.x.min(size.z) >= AROUND
        })
    }

    fn model_path(&self, id: ObjectId) -> Option<&str> {
        let model = self.layout.get(id)?.object.values.model()?;
        Some(&model.path)
    }

    fn object_copy(&self, id: ObjectId) -> Option<LevelObject> {
        self.object_copy(id)
    }

    fn insert_copy(&mut self, object: &LevelObject) -> Option<ObjectId> {
        self.insert_copy(object)
    }

    fn remove(&mut self, id: ObjectId) -> bool {
        self.remove(id)
    }

    fn capture(&self) -> Vec<LevelObject> {
        self.capture()
    }

    fn load(&mut self, objects: &[LevelObject]) {
        self.load_objects(objects);
    }

    fn restore_default(&mut self) {
        self.restore_default();
    }

    fn reset(&mut self) {
        self.reset();
    }

    /// The clips of the level begin again, too.
    fn begin(&mut self) {
        // What a game played is gone already: the editor has put the level back.
        self.start_level_clips();
        self.begin();
    }

    /// Where what the camera follows is, else the middle of the ground.
    fn centre(&self) -> Vec3 {
        let subject = self.subject().and_then(|id| self.pose(id));
        subject.map_or(Vec3::ZERO, |pose| pose.position)
    }

    fn status(&self, editing: bool, selected: Option<ObjectId>) -> String {
        self.modules.status(editing, selected)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use glam::Vec3;

    use super::*;
    use crate::editor::{self, Editor, can_add, count};
    use crate::level::{self, Level};
    use crate::obstacle::{self, MAX_OBSTACLES};
    use crate::placement::AREA;
    use crate::sun::Sun;
    use crate::zone::{Zone, ZoneShape};

    /// Entries of the engine's Add menu.
    const WALL: usize = 0;
    const PILLAR: usize = 1;

    fn at(x: f32) -> Spawn {
        Spawn {
            at: Vec3::new(x, 0.0, 0.0),
            facing: Vec3::X,
        }
    }

    fn editing() -> (Editor<Scene>, Scene, Sun) {
        let mut editor = Editor::default();
        editor.toggle();
        (editor, Scene::new(), Sun::default())
    }

    fn names(scene: &Scene) -> Vec<String> {
        let objects = EditScene::objects(scene);
        objects.map(|object| object.name.to_string()).collect()
    }

    fn zone() -> Zone {
        Zone {
            name: "finish".to_string(),
            pose: Pose {
                position: Vec3::new(9.0, 1.0, 0.0),
                rotation: glam::Quat::IDENTITY,
            },
            shape: ZoneShape::Box {
                half_extents: Vec3::new(2.0, 1.0, 4.0),
            },
        }
    }

    #[test]
    fn add_delete_undo_and_redo() {
        let (mut editor, mut scene, mut sun) = editing();
        editor.add(&mut scene, WALL, at(0.0));
        editor.add(&mut scene, PILLAR, at(5.0));
        let pillar = editor.selected().expect("the new one is selected");
        assert_eq!(names(&scene), ["wall 1", "pillar 1"]);
        editor.delete(&mut scene);
        assert_eq!(names(&scene), ["wall 1"]);
        editor.undo(&mut scene, &mut sun);
        assert_eq!(names(&scene), ["wall 1", "pillar 1"]);
        assert_eq!(scene.pose(pillar).map(|p| p.position.x), Some(5.0));
        assert_eq!(scene.world().props().len(), 3);
        editor.redo(&mut scene, &mut sun);
        assert_eq!(names(&scene), ["wall 1"]);
        assert_eq!(scene.world().props().len(), 2);
    }

    #[test]
    fn a_placed_model_is_selected_and_one_undo_takes_it_away() {
        let (mut editor, mut scene, mut sun) = editing();
        let model = ModelRef {
            path: "models/crate.glb".into(),
            bounds: [Vec3::splat(-0.5), Vec3::splat(0.5)],
            animation: None,
        };
        assert!(editor.add_model(&mut scene, model, Vec3::new(2.0, 0.0, 1.0)));
        let id = editor.selected().expect("the new one is selected");
        assert_eq!(EditScene::model_path(&scene, id), Some("models/crate.glb"));
        assert_eq!(names(&scene), ["model 1"]);
        editor.undo(&mut scene, &mut sun);
        assert!(names(&scene).is_empty());
        editor.redo(&mut scene, &mut sun);
        assert_eq!(scene.pose(id).map(|p| p.position.y), Some(0.5));
        editor.select(Some(id));
        editor.delete(&mut scene);
        assert!(names(&scene).is_empty());
    }

    #[test]
    fn a_level_with_a_zone_is_saved_and_loaded() {
        let (mut editor, mut scene, mut sun) = editing();
        editor.add(&mut scene, WALL, at(0.0));
        editor.add(&mut scene, PILLAR, at(5.0));
        scene.load(&Level {
            zones: vec![zone()],
            ..editor::capture(&scene, sun)
        });
        let saved = editor::capture(&scene, sun);
        assert_eq!(saved.zones, [zone()]);

        let name = format!("arngine-scene-edit-{}.json", std::process::id());
        let path = std::env::temp_dir().join(name);
        level::save_file(&path, &saved, &obstacle::CATALOG).expect("saved");
        let read = level::load_file(&path, &obstacle::CATALOG).expect("read");
        let _ = fs::remove_file(&path);
        assert_eq!(read, saved);

        let mut other = Scene::new();
        editor.load_level(&mut other, &read, &mut sun);
        assert_eq!(editor::capture(&other, sun), saved);
        assert_eq!(names(&other), ["wall 1", "pillar 1"]);
        assert_eq!(other.world().passive.zones.len(), 1);
        editor.undo(&mut other, &mut sun);
        assert!(names(&other).is_empty());
        assert!(other.world().passive.zones.is_empty());
    }

    #[test]
    fn walls_models_and_zones_are_copied_with_what_they_have() {
        let (mut editor, mut scene, mut sun) = editing();
        editor.add(&mut scene, WALL, at(0.0));
        let model = ModelRef {
            path: "models/crate.glb".into(),
            bounds: [Vec3::splat(-0.5), Vec3::splat(0.5)],
            animation: None,
        };
        assert!(editor.add_model(&mut scene, model, Vec3::new(8.0, 0.0, 0.0)));
        let id = editor.selected().expect("the model");
        for (name, value) in [
            (model_object::SCALE, Value::Integer(300)),
            (model_object::COLLIDER, Value::Choice(1)),
            (model_object::MOTION, Value::Choice(1)),
        ] {
            editor.choose(&mut scene, id, name, value);
        }
        scene.load(&Level {
            zones: vec![zone()],
            ..editor::capture(&scene, sun)
        });
        let before = editor::capture(&scene, sun);
        let all: Vec<ObjectId> = EditScene::objects(&scene)
            .chain(editor::zones(&scene))
            .map(|object| object.id)
            .collect();
        for &id in &all {
            editor.toggle_selected(id);
        }
        editor.duplicate(&mut scene);
        assert_eq!(editor.selection().len(), 3);
        assert!(editor.selection().iter().all(|id| !all.contains(id)));
        let after = editor::capture(&scene, sun);
        assert_eq!(names(&scene), ["wall 1", "wall 2", "model 1", "model 2"]);
        assert_eq!(after.objects[3].values, before.objects[1].values);
        let zones: Vec<&str> = after.zones.iter().map(|z| z.name.as_str()).collect();
        assert_eq!(zones, ["finish", "finish 2"]);
        assert_ne!(after.zones[1].pose.position, after.zones[0].pose.position);
        // The copies have bodies of their own.
        assert_eq!(scene.world().props().len(), 3);
        editor.undo(&mut scene, &mut sun);
        assert_eq!(editor::capture(&scene, sun), before);
    }

    #[test]
    fn numbers_go_on_and_the_limits_hold() {
        let (mut editor, mut scene, _) = editing();
        for _ in 0..MAX_OBSTACLES {
            editor.add(&mut scene, WALL, at(500.0));
        }
        let group = &scene.catalog().groups[0];
        assert_eq!(count(&scene, group), MAX_OBSTACLES);
        assert!(!can_add(&scene, PILLAR));
        editor.add(&mut scene, PILLAR, at(0.0));
        assert_eq!(count(&scene, group), MAX_OBSTACLES);
        assert_eq!(names(&scene).last().map(String::as_str), Some("wall 32"));
        let selected = editor.selected().expect("the last added");
        let edits = scene.edits();
        editor.set_position(&mut scene, Vec3::new(1000.0, 1000.0, 0.0));
        let position = scene.pose(selected).expect("it is there").position;
        assert!(position.x <= AREA && position.y <= crate::placement::MAX_HEIGHT);
        assert!(scene.edits() > edits);
    }
}
