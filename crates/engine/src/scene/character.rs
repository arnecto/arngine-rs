//! The characters that a game spawns: walking bodies of the world (`world::Character`) that
//! are objects of the running level like spawned models, with a model or without one. Without
//! one nothing is drawn, which is what the view through somebody's eyes needs.

use glam::{Quat, Vec3};

use super::objects::next_number;
use super::{Scene, SceneObject};
use crate::base::Pose;
use crate::game::CharacterSpawn;
use crate::level::LevelObject;
use crate::model_object;
use crate::object::{ObjectKind, Stands, Turns, Values};
use crate::placement::{clamped, facing, heading, rotation_from_degrees};
use crate::world::{CharacterSpec, ObjectId};

const NAME: &str = "character";
/// The most characters at a time.
const MOST: usize = 64;
/// The fastest a character can be told to go (m/s).
const MOST_SPEED: f32 = 50.0;
/// The highest a character can jump (m).
const MOST_JUMP: f32 = 20.0;

/// The kind of a character. No catalog has it: levels and the editor know no characters.
static KIND: ObjectKind = ObjectKind {
    name: NAME,
    group: 0,
    turns: Turns::Yaw,
    stands: Stands::FreeSpot,
    sections: &[],
    called: |_| NAME,
    // Its feet are what is kept above the ground.
    bounds: |_| [Vec3::new(-0.3, 0.0, -0.3), Vec3::new(0.3, 1.8, 0.3)],
};

/// Turned about the vertical by so many degrees, as `Tick::direction` counts them.
fn turned(yaw: f32) -> Quat {
    rotation_from_degrees([yaw, 0.0, 0.0])
}

/// The size and the skills of `spawn`; an error names what is out of its limits.
fn spec(spawn: &CharacterSpawn) -> Result<CharacterSpec, String> {
    let CharacterSpawn {
        height,
        radius,
        step,
        slope,
        push,
        ..
    } = *spawn;
    for (name, value, least, most) in [
        ("height", height, 0.5, 3.0),
        ("radius", radius, 0.1, 1.0),
        ("step", step, 0.0, 1.0),
        ("slope", slope, 0.0, 80.0),
        ("push", push, 0.0, 10_000.0),
    ] {
        if !(least..=most).contains(&value) {
            return Err(format!("`{name}` must be from {least} to {most}"));
        }
    }
    if radius * 2.0 > height || step * 2.0 > height {
        return Err("`radius` and `step` must be at most half of `height`".to_string());
    }
    Ok(CharacterSpec {
        height,
        radius,
        step,
        slope: slope.to_radians(),
        push,
    })
}

impl Scene {
    /// See `Tick::spawn_character`.
    pub(crate) fn spawn_character(
        &mut self,
        model: Option<&str>,
        spawn: &CharacterSpawn,
    ) -> Result<ObjectId, String> {
        let spec = spec(spawn)?;
        if !spawn.position.is_finite() || !spawn.yaw.is_finite() {
            return Err("the place is none".to_string());
        }
        if self.world.characters().len() >= MOST {
            return Err(format!("there are {MOST} characters, which is the most"));
        }
        let mut values = Values::default();
        if let Some(path) = model {
            let failed = |why: &str| format!("\"{}\": {why}", crate::level::quoted(path));
            // Before anything is read: nothing outside `assets`.
            model_object::check_path(path).map_err(failed)?;
            let model = self.library.model_ref(path).map_err(|why| failed(&why))?;
            values = values.with_model(Some(model));
        }
        let pose = Pose {
            position: spawn.position,
            rotation: turned(spawn.yaw),
        };
        let pose = clamped(pose, (KIND.bounds)(&values));
        let others = self.layout.all().chain(self.runtime.spawned());
        let number = next_number(others, &KIND, &values);
        let id = self.world.ids.issue();
        self.world.add_character(id, spec, pose);
        self.runtime.add(SceneObject {
            id,
            object: LevelObject {
                kind: &KIND,
                number,
                pose,
                values,
            },
        });
        Ok(id)
    }

    /// See `Tick::walk`.
    pub(crate) fn walk(&mut self, id: ObjectId, velocity: Vec3) -> bool {
        let fair = velocity.is_finite() && velocity.length() <= MOST_SPEED;
        fair && self.world.walk(id, velocity)
    }

    /// See `Tick::jump`.
    pub(crate) fn jump(&mut self, id: ObjectId, height: f32) -> bool {
        height > 0.0 && height <= MOST_JUMP && self.world.jump(id, height)
    }

    /// See `Tick::turn`.
    pub(crate) fn turn(&mut self, id: ObjectId, yaw: f32) -> bool {
        yaw.is_finite() && self.world.turn_character(id, turned(yaw))
    }

    /// See `Tick::on_ground`.
    pub(crate) fn on_ground(&self, id: ObjectId) -> bool {
        self.world.character(id).is_some_and(|c| c.on_ground())
    }

    /// Puts a character somewhere else: upright, whatever `pose` says.
    pub(super) fn put_character(&mut self, id: ObjectId, pose: Pose) -> bool {
        let rotation = facing(heading(pose.rotation));
        self.world.place_character(id, Pose { rotation, ..pose })
    }
}
