//! The layout of a scene as plain data, and the rules that hold for its objects whatever
//! their kind: the values of a new one, its number, the property that only one object has,
//! and how the props of the world follow the list.

use crate::level::LevelObject;
use crate::model_collider;
use crate::model_library::ModelLibrary;
use crate::model_object;
use crate::object::{MAX_NUMBER, ObjectKind, PropertyKind, Value, Values};
use crate::obstacle::ObstacleKind;
use crate::world::{ObjectId, PropSpec, World};

/// An object of the layout: `level::LevelObject` with the id it has while the program runs.
#[derive(Clone, Debug, PartialEq)]
pub struct SceneObject {
    pub id: ObjectId,
    pub object: LevelObject,
}

/// Where everything stands when the scene is reset: what undo copies.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    /// The engine's own objects, in the order in which their bodies are added.
    pub(super) own: Vec<SceneObject>,
    /// The engine's models, whose bodies are the solids of the world, in the same order.
    pub(super) models: Vec<SceneObject>,
    /// Those of each module, in the order of the modules.
    pub(super) modules: Vec<Vec<SceneObject>>,
}

impl Layout {
    /// The engine's models, in their order.
    pub fn models(&self) -> &[SceneObject] {
        &self.models
    }

    /// The engine's own objects with bodies, in their order.
    pub fn objects(&self) -> &[SceneObject] {
        &self.own
    }

    /// All objects, in the order of level files and of the object list: those of the
    /// modules, then the engine's own, then its models.
    pub(super) fn all(&self) -> impl Iterator<Item = &SceneObject> + Clone {
        self.modules
            .iter()
            .flatten()
            .chain(&self.own)
            .chain(&self.models)
    }

    pub(super) fn get(&self, id: ObjectId) -> Option<&SceneObject> {
        self.all().find(|object| object.id == id)
    }

    pub(super) fn get_mut(&mut self, id: ObjectId) -> Option<&mut SceneObject> {
        let engine = self.own.iter_mut().chain(&mut self.models);
        let mut all = self.modules.iter_mut().flatten().chain(engine);
        all.find(|object| object.id == id)
    }

    /// The module whose object `id` is; `None` for the engine's own and for no object.
    pub(super) fn module_of(&self, id: ObjectId) -> Option<usize> {
        let mut modules = self.modules.iter();
        modules.position(|objects| objects.iter().any(|object| object.id == id))
    }

    /// The list of a module, or the engine's own.
    pub(super) fn list_mut(&mut self, module: Option<usize>) -> &mut Vec<SceneObject> {
        match module {
            Some(index) => &mut self.modules[index],
            None => &mut self.own,
        }
    }

    /// The list that holds the objects of `kind`, which `module` owns.
    pub(super) fn list_of(
        &mut self,
        kind: &ObjectKind,
        module: Option<usize>,
    ) -> &mut Vec<SceneObject> {
        match module {
            None if is_model(kind) => &mut self.models,
            module => self.list_mut(module),
        }
    }
}

/// Whether objects of this kind are the engine's models.
pub(super) fn is_model(kind: &ObjectKind) -> bool {
    kind.name == model_object::KIND_NAME
}

/// The body that an object of this kind has in the world; `None` if the engine has none
/// for the kind.
pub(super) fn prop_spec(kind: &ObjectKind) -> Option<PropSpec> {
    ObstacleKind::of(kind).map(ObstacleKind::prop)
}

/// The defaults of `kind`, then `set` brought within the limits of the properties.
pub(super) fn values_of(kind: &ObjectKind, set: &[(&'static str, Value)]) -> Values {
    let mut values = Values::new(kind.properties().map(|p| (p.name, p.default)).collect());
    for &(name, value) in set {
        if let Some(property) = kind.property(name) {
            values.set(name, property.limited(value));
        }
    }
    values
}

/// The number after those of the objects that are called like one of `kind` with `values`.
pub(super) fn next_number<'a>(
    objects: impl Iterator<Item = &'a SceneObject>,
    kind: &ObjectKind,
    values: &Values,
) -> u32 {
    let called = (kind.called)(values);
    let same = objects.filter(|o| (o.object.kind.called)(&o.object.values) == called);
    let highest = same.map(|o| o.object.number).max().unwrap_or(0);
    (highest + 1).min(MAX_NUMBER)
}

/// Whether `name` is what the user calls `object`, for example "wall 2". No allocation.
pub(super) fn is_called(object: &LevelObject, name: &str) -> bool {
    let rest = name.strip_prefix((object.kind.called)(&object.values));
    let number = rest.and_then(|rest| rest.strip_prefix(' '));
    number.and_then(|number| number.parse().ok()) == Some(object.number)
}

/// Gives each property of `kind` that exactly one object has to the first of the kind, if
/// none has it.
pub(super) fn keep_only_ones(objects: &mut [SceneObject], kind: &ObjectKind) {
    for property in kind.properties() {
        if !matches!(property.kind, PropertyKind::OnlyOne { .. }) {
            continue;
        }
        let has = objects
            .iter()
            .any(|o| o.object.kind == kind && o.object.values.flag(property.name));
        if !has && let Some(first) = objects.iter_mut().find(|o| o.object.kind == kind) {
            first.object.values.set(property.name, Value::Flag(true));
        }
    }
}

/// After an object of `kind` was taken out at `place` among its kind: gives what only one
/// has, if it was that one's, to the object now in that place, else to the last.
pub(super) fn hand_on_only_ones(objects: &mut [SceneObject], kind: &ObjectKind, place: usize) {
    for property in kind.properties() {
        if !matches!(property.kind, PropertyKind::OnlyOne { .. }) {
            continue;
        }
        let of_kind = |o: &&mut SceneObject| o.object.kind == kind;
        if objects
            .iter()
            .any(|o| o.object.kind == kind && o.object.values.flag(property.name))
        {
            continue;
        }
        let count = objects.iter_mut().filter(of_kind).count();
        let at = place.min(count.saturating_sub(1));
        if let Some(next) = objects.iter_mut().filter(of_kind).nth(at) {
            next.object.values.set(property.name, Value::Flag(true));
        }
    }
}

/// Gives the property `name`, that only one object of a kind has, to `id` and takes it
/// from the others.
pub(super) fn give_only_one(objects: &mut [SceneObject], id: ObjectId, name: &str) {
    let Some(kind) = objects.iter().find(|o| o.id == id).map(|o| o.object.kind) else {
        return;
    };
    for object in objects.iter_mut().filter(|o| o.object.kind == kind) {
        let has = Value::Flag(object.id == id);
        object.object.values.set(name, has);
    }
}

/// Puts `object` into the world as a prop at `index` of `World::props`. An object without
/// a body puts none.
pub(super) fn insert_prop(world: &mut World, index: usize, object: &SceneObject) {
    if let Some(spec) = prop_spec(object.object.kind) {
        world.insert_prop(index, object.id, spec, object.object.pose);
    }
}

/// Puts the body of the model `object` into the world at `index` of its list of solids.
pub(super) fn insert_model(
    world: &mut World,
    library: &mut ModelLibrary,
    index: usize,
    object: &SceneObject,
) {
    if let Some(spec) = model_collider::solid(library, &object.object.values) {
        world.insert_solid(index, object.id, spec, object.object.pose);
    }
}

/// The place of the model at `at` of `models` in its list of solids of the world: how many
/// before it move as it does.
pub(super) fn rank(models: &[SceneObject], at: usize) -> usize {
    let moves = model_collider::moves(&models[at].object.values);
    let before = models[..at].iter();
    before
        .filter(|o| model_collider::moves(&o.object.values) == moves)
        .count()
}

/// Makes `current` and the solids of the world those of `target`, as `change_to` does for
/// the props. A model whose values changed gets a new body.
pub(super) fn change_models(
    world: &mut World,
    library: &mut ModelLibrary,
    current: &mut Vec<SceneObject>,
    target: &[SceneObject],
) {
    current.retain(|object| {
        let stays = target.iter().any(|wanted| wanted.id == object.id);
        if !stays {
            world.remove_solid(object.id);
        }
        stays
    });
    for (index, wanted) in target.iter().enumerate() {
        let before = current
            .iter()
            .position(|o| o.id == wanted.id)
            .map(|found| current.remove(found));
        current.insert(index, wanted.clone());
        let place = rank(current, index);
        match before {
            Some(before) if before.object.values == wanted.object.values => {
                world.reorder_solid(wanted.id, place);
                if before.object.pose != wanted.object.pose {
                    world.place_solid(wanted.id, wanted.object.pose);
                }
            }
            _ => {
                world.remove_solid(wanted.id);
                insert_model(world, library, place, wanted);
            }
        }
    }
}

/// Makes `current` and the props of the world those of `target` (undo and redo). What stays
/// is only moved, and only if the layout has it somewhere else than before. The props are
/// the ground and then these objects, in this order.
pub(super) fn change_to(world: &mut World, current: &mut Layout, target: &Layout) {
    current.own.retain(|object| {
        let stays = target.get(object.id).is_some();
        if !stays {
            world.remove_prop(object.id);
        }
        stays
    });
    // Bring the rest into the order of `target`, in which a reset creates them.
    for (index, wanted) in target.own.iter().enumerate() {
        match current.own.iter().position(|o| o.id == wanted.id) {
            Some(found) => {
                let before = current.own.remove(found);
                current.own.insert(index, wanted.clone());
                world.reorder_prop(wanted.id, index + 1);
                if before.object.pose != wanted.object.pose {
                    world.place_prop(wanted.id, wanted.object.pose);
                }
            }
            None => {
                current.own.insert(index, wanted.clone());
                insert_prop(world, index + 1, wanted);
            }
        }
    }
}
