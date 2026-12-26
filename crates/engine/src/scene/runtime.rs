//! What a game does to the running level: models and characters (`character`) that it
//! spawns, objects that it removes, clips that it plays (`animation`) and things that it
//! attaches to bones (`attach`), and what of the picture each is seen in (`seen`). None of it is in the layout, so the level and the editor's
//! work stay as they are, and building the world anew (`Scene::reset`) undoes it all. The
//! props and solids of the world then are no longer those of the layout, so every change of
//! the layout begins with `drop_runtime`.

use glam::Vec3;

use super::attach::Attachments;
use super::objects::{is_model, next_number, values_of};
use super::seen::Seen;
use super::{Layout, Scene, SceneObject};
use crate::animation::Animations;
use crate::base::{from_rapier, to_rapier};
use crate::game::{ModelSpawn, Velocity};
use crate::level::LevelObject;
use crate::model_collider::{self, ColliderKind};
use crate::model_object;
use crate::object::Value;
use crate::placement::clamped;
use crate::world::{ObjectId, Solid};

/// The largest impulse and coordinate of its point that are accepted, far above what makes
/// sense: beyond it the simulation could get values that are no numbers.
const MOST_PUSH: f32 = 1.0e7;

#[derive(Default)]
pub(super) struct Runtime {
    /// In the order of their spawning, which is that of their bodies.
    spawned: Vec<SceneObject>,
    /// Objects of the layout that are out of the world.
    removed: Vec<ObjectId>,
    /// What the characters play: the clips of the level, and what a game plays.
    pub(super) animations: Animations,
    /// A game has played or stopped a clip. The clips of the level alone are no reason to put
    /// the level back.
    pub(super) played: bool,
    /// What is at their bones. It only looks: it is not in the state hash.
    pub(super) attachments: Attachments,
    /// What is not seen in both the picture and the shadows. It only looks, too.
    pub(super) seen: Seen,
}

impl Runtime {
    pub(super) fn clear(&mut self) {
        self.spawned.clear();
        self.removed.clear();
        self.animations.clear();
        self.played = false;
        self.attachments.clear();
        self.seen.clear();
    }

    /// Whether the world is that of the layout, and a game has changed nothing that
    /// characters play or hold, nor in how things are seen.
    fn is_empty(&self) -> bool {
        self.spawned.is_empty()
            && self.removed.is_empty()
            && !self.played
            && self.attachments.is_empty()
            && self.seen.is_empty()
    }

    pub(super) fn spawned(&self) -> &[SceneObject] {
        &self.spawned
    }

    pub(super) fn add(&mut self, object: SceneObject) {
        self.spawned.push(object);
    }

    fn has(&self, id: ObjectId) -> bool {
        !self.removed.contains(&id)
    }

    /// The object `id` of the running level.
    pub(super) fn find<'a>(&'a self, layout: &'a Layout, id: ObjectId) -> Option<&'a SceneObject> {
        let level = layout.get(id).filter(|_| self.has(id));
        level.or_else(|| self.spawned.iter().find(|o| o.id == id))
    }

    /// The models of the running level, and the characters that have one.
    pub(super) fn models<'a>(
        &'a self,
        layout: &'a Layout,
    ) -> impl Iterator<Item = &'a SceneObject> {
        let level = layout.models.iter().filter(|o| self.has(o.id));
        let spawned = self.spawned.iter();
        level.chain(spawned.filter(|o| o.object.values.model().is_some()))
    }
}

impl Scene {
    /// Puts the level back if a game has spawned, removed or attached something, plays a clip
    /// or has changed how something is seen.
    pub(super) fn drop_runtime(&mut self) {
        if !self.runtime.is_empty() {
            self.reset();
        }
    }

    pub(super) fn find(&self, id: ObjectId) -> Option<&SceneObject> {
        self.runtime.find(&self.layout, id)
    }

    /// The objects of the running level: the layout's in its order, then the spawned ones.
    pub(super) fn live(&self) -> impl Iterator<Item = &SceneObject> {
        let level = self.layout.all().filter(|o| self.runtime.has(o.id));
        level.chain(self.runtime.spawned.iter())
    }

    pub(crate) fn object_ids(&self) -> impl Iterator<Item = ObjectId> + '_ {
        self.live().map(|object| object.id)
    }

    pub(crate) fn name(&self, id: ObjectId) -> Option<String> {
        let object = &self.find(id)?.object;
        let called = (object.kind.called)(&object.values);
        Some(format!("{called} {}", object.number))
    }

    pub(crate) fn kind(&self, id: ObjectId) -> Option<&'static str> {
        Some(self.find(id)?.object.kind.name)
    }

    pub(crate) fn model_of(&self, id: ObjectId) -> Option<&str> {
        Some(&self.find(id)?.object.values.model()?.path)
    }

    fn loose(&self, id: ObjectId) -> Option<&Solid> {
        self.world.loose().iter().find(|solid| solid.id() == id)
    }

    pub(crate) fn is_movable(&self, id: ObjectId) -> bool {
        if self.loose(id).is_some() {
            return true;
        }
        let Some(index) = self.layout.module_of(id) else {
            return false;
        };
        let mut moves = false;
        self.modules.0[index].movers(&self.world, &mut |other, _| moves |= other == id);
        moves
    }

    pub(crate) fn velocity(&self, id: ObjectId) -> Option<Velocity> {
        if let Some(character) = self.world.character(id) {
            return Some(Velocity {
                linear: character.velocity(),
                angular: Vec3::ZERO,
            });
        }
        let (linear, angular) = match self.loose(id) {
            Some(solid) => {
                let body = &self.world.physics.bodies[solid.body()];
                (from_rapier(body.linvel()), from_rapier(body.angvel()))
            }
            None => {
                let index = self.layout.module_of(id)?;
                self.modules.0[index].velocity(&self.world, id)?
            }
        };
        Some(Velocity { linear, angular })
    }

    /// See `Tick::apply_impulse`.
    pub(crate) fn apply_impulse(
        &mut self,
        id: ObjectId,
        impulse: Vec3,
        point: Option<Vec3>,
    ) -> bool {
        let fair = |v: Vec3| v.is_finite() && v.abs().max_element() <= MOST_PUSH;
        if !fair(impulse) || !point.is_none_or(fair) {
            return false;
        }
        let Some(handle) = self.loose(id).map(Solid::body) else {
            return false;
        };
        let body = &mut self.world.physics.bodies[handle];
        match point {
            Some(point) => {
                body.apply_impulse_at_point(to_rapier(impulse), to_rapier(point), true);
            }
            None => body.apply_impulse(to_rapier(impulse), true),
        }
        true
    }

    /// See `Tick::spawn`.
    pub(crate) fn spawn_model(
        &mut self,
        path: &str,
        spawn: &ModelSpawn,
    ) -> Result<ObjectId, String> {
        let failed = |why: &str| format!("spawning \"{}\": {why}", crate::level::quoted(path));
        let ModelSpawn {
            pose,
            scale,
            collider,
            movable,
        } = *spawn;
        if !pose.position.is_finite() || !pose.rotation.is_normalized() {
            return Err(failed("the pose is none"));
        }
        if !(0.1..=10.0).contains(&scale) {
            return Err(failed("the scale must be from 0.1 to 10"));
        }
        let kind = self.catalog.kind(model_object::KIND_NAME);
        let kind = kind.filter(|kind| is_model(kind));
        let kind = kind.ok_or_else(|| failed("this scene holds no models"))?;
        let most = self.catalog.groups.get(kind.group).map_or(0, |g| g.most);
        let models = self.runtime.models(&self.layout).count();
        if models >= most {
            return Err(failed("there is no room for one more model"));
        }
        // Before anything is read: nothing outside `assets`.
        model_object::check_path(path).map_err(failed)?;
        let model = self.library.model_ref(path).map_err(|why| failed(&why))?;
        let values = values_of(
            kind,
            &[
                (
                    model_object::SCALE,
                    Value::Integer((scale * 100.0).round() as i32),
                ),
                (
                    model_object::COLLIDER,
                    Value::Choice(match collider {
                        ColliderKind::Box => 0,
                        ColliderKind::Hull => 1,
                        ColliderKind::Mesh => 2,
                    }),
                ),
                (model_object::MOTION, Value::Choice(usize::from(movable))),
            ],
        )
        .with_model(Some(model));
        let pose = clamped(pose, (kind.bounds)(&values));
        let spec = model_collider::solid(&mut self.library, &values)
            .ok_or_else(|| failed("it has no body"))?;
        let number = next_number(
            self.layout.all().chain(&self.runtime.spawned),
            kind,
            &values,
        );
        let id = self.world.ids.issue();
        // After all others.
        self.world.insert_solid(usize::MAX, id, spec, pose);
        self.runtime.spawned.push(SceneObject {
            id,
            object: LevelObject {
                kind,
                number,
                pose,
                values,
            },
        });
        if !movable {
            self.props_changed();
        }
        Ok(id)
    }

    /// See `Tick::set_solid`.
    pub(crate) fn set_solid(&mut self, id: ObjectId, solid: bool) -> bool {
        // Only what is spawned: an object of the level would stay so in the editor.
        let spawned = self.runtime.spawned.iter().any(|object| object.id == id);
        if !spawned || !self.world.enable_solid(id, solid) {
            return false;
        }
        self.props_changed();
        true
    }

    /// See `Tick::remove`.
    pub(crate) fn despawn(&mut self, id: ObjectId) -> bool {
        if self.layout.module_of(id).is_some() || self.find(id).is_none() {
            return false;
        }
        let still = self.loose(id).is_none() && self.world.character(id).is_none();
        let world = &mut self.world;
        if !world.remove_prop(id) && !world.remove_solid(id) && !world.remove_character(id) {
            return false;
        }
        match self.runtime.spawned.iter().position(|o| o.id == id) {
            Some(index) => {
                self.runtime.spawned.remove(index);
            }
            None => self.runtime.removed.push(id),
        }
        self.moved.retain(|&other| other != id);
        self.runtime.animations.remove(id);
        self.runtime.attachments.remove(id);
        self.runtime.seen.remove(id);
        if still {
            self.props_changed();
        }
        true
    }
}
