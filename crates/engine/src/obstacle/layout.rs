//! The obstacles of a level: where each stands, as plain data, and what keeps the props of
//! the world the same as that list while it is edited, undone and reset.

use std::ops::{Deref, DerefMut};

use crate::base::Pose;
use crate::obstacle::{MAX_OBSTACLES, ObstacleKind};
use crate::world::{ObjectId, ObjectIds, World};

/// Identifies one obstacle for as long as it exists, including through undo and redo: the
/// id of its prop in the world.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ObstacleId(ObjectId);

impl ObstacleId {
    /// For an obstacle of a scene that is part of the program; the world has to take note of
    /// the id (`ObjectIds::use_up`).
    pub const fn from_object(id: ObjectId) -> Self {
        Self(id)
    }

    pub const fn object(self) -> ObjectId {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Obstacle {
    pub id: ObstacleId,
    pub kind: ObstacleKind,
    /// Tells obstacles of one kind apart in the object list, from 1.
    pub number: u32,
    pub pose: Pose,
}

/// The obstacles of a layout, at most `MAX_OBSTACLES`, in the order in which they are added
/// to the world. A scene holds them beside its world, in the layout that undo copies, and
/// brings each change to both with the methods that take the world. They count on the
/// world's props being the ground and then these obstacles.
///
/// As a slice they can be read, and changed in a layout that no world has yet.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Obstacles(Vec<Obstacle>);

impl From<Vec<Obstacle>> for Obstacles {
    fn from(obstacles: Vec<Obstacle>) -> Self {
        Self(obstacles)
    }
}

impl Deref for Obstacles {
    type Target = [Obstacle];

    fn deref(&self) -> &[Obstacle] {
        &self.0
    }
}

impl DerefMut for Obstacles {
    fn deref_mut(&mut self) -> &mut [Obstacle] {
        &mut self.0
    }
}

impl Obstacles {
    /// Those of a level, given as kind, number and pose, with new ids. What is too many is
    /// left out.
    pub fn with_ids(
        obstacles: impl IntoIterator<Item = (ObstacleKind, u32, Pose)>,
        ids: &mut ObjectIds,
    ) -> Self {
        let obstacles = obstacles.into_iter().take(MAX_OBSTACLES);
        let with_id = |(kind, number, pose)| Obstacle {
            id: ObstacleId(ids.issue()),
            kind,
            number,
            pose,
        };
        Self(obstacles.map(with_id).collect())
    }

    pub fn get(&self, id: ObstacleId) -> Option<&Obstacle> {
        self.iter().find(|o| o.id == id)
    }

    /// The obstacle that is the object `id`.
    pub fn id_of(&self, id: ObjectId) -> Option<ObstacleId> {
        self.get(ObstacleId(id)).map(|o| o.id)
    }

    /// The obstacle that the user calls `name`, for example "wall 2".
    pub fn find(&self, name: &str) -> Option<ObjectId> {
        let called = |o: &&Obstacle| {
            let rest = name.strip_prefix(o.kind.name());
            let number = rest.and_then(|rest| rest.strip_prefix(' '));
            number.and_then(|number| number.parse().ok()) == Some(o.number)
        };
        self.iter().find(called).map(|o| o.id.0)
    }

    /// Where the obstacle that is the object `id` stands.
    pub fn pose(&self, id: ObjectId) -> Option<Pose> {
        self.get(ObstacleId(id)).map(|o| o.pose)
    }

    /// Puts all of them into a world that has none yet.
    pub fn build(&self, world: &mut World) {
        for obstacle in self.iter() {
            world.add_prop(obstacle.id.0, obstacle.kind.prop(), obstacle.pose);
        }
    }

    /// Adds one after the others, with the next number of its kind; `None` if there are
    /// `MAX_OBSTACLES`.
    pub fn add(&mut self, world: &mut World, kind: ObstacleKind, pose: Pose) -> Option<ObstacleId> {
        if self.len() >= MAX_OBSTACLES {
            return None;
        }
        let id = ObstacleId(world.ids.issue());
        let same_kind = self.iter().filter(|o| o.kind == kind);
        let number = same_kind.map(|o| o.number).max().unwrap_or(0) + 1;
        self.0.push(Obstacle {
            id,
            kind,
            number,
            pose,
        });
        world.add_prop(id.0, kind.prop(), pose);
        Some(id)
    }

    /// Moves one. Returns whether there is one with this id.
    pub fn place(&mut self, world: &mut World, id: ObstacleId, pose: Pose) -> bool {
        let found = self.0.iter_mut().find(|o| o.id == id);
        if let Some(obstacle) = found {
            obstacle.pose = pose;
            world.place_prop(id.0, pose)
        } else {
            false
        }
    }

    /// Takes one out. Returns whether there was one with this id. The props after it move up
    /// one place.
    pub fn remove(&mut self, world: &mut World, id: ObstacleId) -> bool {
        let Some(index) = self.iter().position(|o| o.id == id) else {
            return false;
        };
        self.0.remove(index);
        world.remove_prop(id.0)
    }

    /// Makes these obstacles and the props of the world those of `target` (undo and redo).
    /// What stays is only moved, and only if it stands somewhere else.
    pub fn change_to(&mut self, world: &mut World, target: &Self) {
        let mut index = 0;
        while index < self.len() {
            let id = self[index].id;
            if target.get(id).is_some() {
                index += 1;
            } else {
                self.remove(world, id);
            }
        }
        // Bring the rest into the order of `target`, in which a reset creates them.
        for (index, &wanted) in target.iter().enumerate() {
            if let Some(found) = self.iter().position(|o| o.id == wanted.id) {
                let current = self.0.remove(found);
                self.0.insert(index, current);
                world.reorder_prop(wanted.id.0, index + 1);
                if current.pose != wanted.pose {
                    self.place(world, wanted.id, wanted.pose);
                }
            } else {
                self.0.insert(index, wanted);
                world.insert_prop(index + 1, wanted.id.0, wanted.kind.prop(), wanted.pose);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use glam::{Quat, Vec3};

    use super::*;
    use crate::world::{PropLook, PropSpec};

    fn world() -> World {
        let ground = PropSpec {
            half_extents: Vec3::new(100.0, 0.5, 100.0),
            friction: 0.6,
            restitution: 0.1,
            look: PropLook::plain([0.3; 3]),
        };
        World::new(ground, Vec3::NEG_Y * 0.5)
    }

    fn at(x: f32) -> Pose {
        Pose {
            position: Vec3::new(x, 2.0, 0.0),
            rotation: Quat::from_rotation_y(0.3),
        }
    }

    /// The props of `world` are the ground and then `obstacles`.
    fn check(obstacles: &Obstacles, world: &World, what: &str) {
        let props = world.props();
        assert_eq!(props.len(), 1 + obstacles.len(), "{what}");
        assert_eq!(props[0].id(), ObjectId::GROUND);
        for (prop, obstacle) in props[1..].iter().zip(obstacles.iter()) {
            assert_eq!((prop.id(), prop.pose()), (obstacle.id.0, obstacle.pose));
            let half = obstacle.kind.half_extents();
            assert_eq!(prop.half_extents(), half, "{what}");
        }
    }

    #[test]
    fn the_props_follow_every_change_and_undo() {
        let mut world = world();
        let level = [
            (ObstacleKind::Wall, 4, at(0.0)),
            (ObstacleKind::Pillar, 1, at(5.0)),
        ];
        let mut obstacles = Obstacles::with_ids(level, &mut world.ids);
        obstacles.build(&mut world);
        check(&obstacles, &world, "built");
        let start = obstacles.clone();
        let (wall, pillar) = (start[0].id, start[1].id);

        let second = obstacles.add(&mut world, ObstacleKind::Wall, at(9.0));
        let second = second.expect("there is room");
        assert_eq!(obstacles.get(second).map(|o| o.number), Some(5));
        assert!(obstacles.remove(&mut world, wall));
        assert!(obstacles.place(&mut world, pillar, at(-5.0)));
        check(&obstacles, &world, "edited");
        assert!(!obstacles.remove(&mut world, wall));
        assert!(!obstacles.place(&mut world, wall, at(1.0)));
        assert_eq!(obstacles.id_of(second.object()), Some(second));
        assert_eq!(obstacles.id_of(ObjectId::GROUND), None);
        assert_eq!(obstacles.find("wall 5"), Some(second.object()));
        assert_eq!(obstacles.pose(second.object()), Some(at(9.0)));
        for name in ["wall 4", "wall", "wall5", "wall five", "pillar 5"] {
            assert_eq!(obstacles.find(name), None, "{name}");
        }

        let edited = obstacles.clone();
        obstacles.change_to(&mut world, &start);
        assert_eq!(obstacles, start);
        check(&obstacles, &world, "undone");
        obstacles.change_to(&mut world, &edited);
        assert_eq!(obstacles, edited);
        check(&obstacles, &world, "redone");
    }

    #[test]
    fn there_are_never_too_many() {
        let mut world = world();
        let many = (0..40).map(|number| (ObstacleKind::LowBlock, number, at(number as f32)));
        let mut obstacles = Obstacles::with_ids(many, &mut world.ids);
        obstacles.build(&mut world);
        assert_eq!(obstacles.len(), MAX_OBSTACLES);
        assert_eq!(obstacles.add(&mut world, ObstacleKind::Wall, at(0.0)), None);
        check(&obstacles, &world, "full");
    }
}
