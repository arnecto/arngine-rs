//! Obstacles: immovable boxes of a few kinds that the levels of any program may hold. Each
//! kind has a size, a surface and looks of its own; a level says only which stand where.
//! `CATALOG` describes them; a module may also list them in its `object::Catalog` (`GROUP`,
//! `ObstacleKind::object_kind`, `ObstacleKind::addition`). `Obstacles` keeps which stand
//! where and puts them into the world as props.

use glam::Vec3;

use crate::base::Pose;
use crate::object::{Addition, CUBE_ICON, Catalog, Group, ObjectKind, Stands, Turns, Values};
use crate::placement::clamped;
use crate::world::{PropLook, PropSpec};

mod layout;

pub use layout::{Obstacle, ObstacleId, Obstacles};

/// The most obstacles a level can hold.
pub const MAX_OBSTACLES: usize = 32;
/// How steeply a new ramp rises, in degrees.
pub const RAMP_ANGLE_DEG: f32 = 15.0;

const FRICTION: f32 = 0.6;
const RESTITUTION: f32 = 0.1;

/// The obstacles in the object list. For `Catalog::groups`.
pub const GROUP: Group = Group {
    title: "OBSTACLES",
    many: "obstacles",
    icon: CUBE_ICON,
    least: 0,
    most: MAX_OBSTACLES,
    needed: "",
};

/// The catalog of a scene that no module adds to: the obstacles alone.
pub static CATALOG: Catalog = Catalog {
    groups: &[GROUP],
    kinds: &[
        ObstacleKind::Wall.object_kind(0),
        ObstacleKind::Pillar.object_kind(0),
        ObstacleKind::Ramp.object_kind(0),
        ObstacleKind::ThinPillar.object_kind(0),
        ObstacleKind::NarrowBarrier.object_kind(0),
        ObstacleKind::LowBlock.object_kind(0),
    ],
    additions: &[
        ObstacleKind::Wall.addition(),
        ObstacleKind::Pillar.addition(),
        ObstacleKind::Ramp.addition(),
        ObstacleKind::ThinPillar.addition(),
        ObstacleKind::NarrowBarrier.addition(),
        ObstacleKind::LowBlock.addition(),
    ],
    older: None,
    objects: "obstacle",
    keys: "",
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObstacleKind {
    Wall,
    /// Square, thick.
    Pillar,
    /// A launch ramp: a thin plank, which is put down tilted by `RAMP_ANGLE_DEG`.
    Ramp,
    /// A post, to hit along a narrow line.
    ThinPillar,
    /// A narrow solid block, for hits on a part of the width; 0.6 m wide along z.
    NarrowBarrier,
    /// A long low block, 2 m long along z.
    LowBlock,
}

impl ObstacleKind {
    /// Every kind, in declaration order (they are drawn in this order).
    pub const ALL: [Self; 6] = [
        Self::Wall,
        Self::Pillar,
        Self::Ramp,
        Self::ThinPillar,
        Self::NarrowBarrier,
        Self::LowBlock,
    ];

    pub const fn half_extents(self) -> Vec3 {
        match self {
            Self::Wall => Vec3::new(0.5, 1.5, 8.0),
            Self::Pillar => Vec3::new(0.4, 2.0, 0.4),
            Self::Ramp => Vec3::new(2.5, 0.03, 1.5),
            Self::ThinPillar => Vec3::new(0.125, 2.0, 0.125),
            Self::NarrowBarrier => Vec3::new(0.25, 0.5, 0.3),
            Self::LowBlock => Vec3::new(0.2, 0.175, 1.0),
        }
    }

    /// Minimum and maximum corner in its own frame.
    pub fn bounds(self) -> [Vec3; 2] {
        let half = self.half_extents();
        [-half, half]
    }

    fn look(self) -> PropLook {
        PropLook::plain(match self {
            Self::Wall => [0.55, 0.5, 0.42],
            Self::Pillar => [0.85, 0.6, 0.1],
            Self::Ramp => [0.45, 0.32, 0.2],
            Self::ThinPillar => [0.1, 0.45, 0.75],
            Self::NarrowBarrier => [0.8, 0.8, 0.76],
            Self::LowBlock => [0.2, 0.55, 0.3],
        })
    }

    /// An obstacle of this kind for `World::add_prop`.
    pub fn prop(self) -> PropSpec {
        PropSpec {
            half_extents: self.half_extents(),
            friction: FRICTION,
            restitution: RESTITUTION,
            look: self.look(),
        }
    }

    /// Its name in level files, which never changes.
    const fn file_name(self) -> &'static str {
        match self {
            Self::Wall => "wall",
            Self::Pillar => "pillar",
            Self::Ramp => "ramp",
            Self::ThinPillar => "thin-pillar",
            Self::NarrowBarrier => "narrow-barrier",
            Self::LowBlock => "low-block",
        }
    }

    const fn stands(self) -> Stands {
        match self {
            Self::Ramp => Stands::Rising(RAMP_ANGLE_DEG),
            Self::Wall | Self::Pillar | Self::ThinPillar | Self::NarrowBarrier | Self::LowBlock => {
                Stands::AtPoint
            }
        }
    }

    /// What the user calls it.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Wall => "wall",
            Self::Pillar => "pillar",
            Self::Ramp => "ramp",
            Self::ThinPillar => "thin pillar",
            Self::NarrowBarrier => "narrow barrier",
            Self::LowBlock => "low block",
        }
    }

    /// Its description for `Catalog::kinds`; `group` is the place of `GROUP` in
    /// `Catalog::groups`. Level files have these names, so they never change.
    pub const fn object_kind(self, group: usize) -> ObjectKind {
        type Called = fn(&Values) -> &'static str;
        type Bounds = fn(&Values) -> [Vec3; 2];
        let (called, bounds): (Called, Bounds) = match self {
            Self::Wall => (|_| Self::Wall.name(), |_| Self::Wall.bounds()),
            Self::Pillar => (|_| Self::Pillar.name(), |_| Self::Pillar.bounds()),
            Self::Ramp => (|_| Self::Ramp.name(), |_| Self::Ramp.bounds()),
            Self::ThinPillar => (|_| Self::ThinPillar.name(), |_| Self::ThinPillar.bounds()),
            Self::NarrowBarrier => (
                |_| Self::NarrowBarrier.name(),
                |_| Self::NarrowBarrier.bounds(),
            ),
            Self::LowBlock => (|_| Self::LowBlock.name(), |_| Self::LowBlock.bounds()),
        };
        ObjectKind {
            name: self.file_name(),
            group,
            turns: Turns::Yaw,
            stands: self.stands(),
            sections: &[],
            called,
            bounds,
        }
    }

    /// Its entry of the Add menu, for `Catalog::additions`.
    pub const fn addition(self) -> Addition {
        let label = match self {
            Self::Wall => "Wall",
            Self::Pillar => "Pillar",
            Self::Ramp => "Ramp",
            Self::ThinPillar => "Thin pillar",
            Self::NarrowBarrier => "Narrow barrier",
            Self::LowBlock => "Low block",
        };
        Addition {
            label,
            kind: self.file_name(),
            values: &[],
        }
    }

    /// The obstacle that an object of a level is; `None` if it is something else.
    pub fn of(kind: &ObjectKind) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.object_kind(0) == *kind)
    }

    /// Where a new one stands that is put at `at`: on the ground, within the limits of
    /// `placement`. A ramp rises along the horizontal direction `along`.
    pub fn new_pose(self, at: Vec3, along: Vec3) -> Pose {
        let rotation = self.stands().rotation(along);
        let position = Vec3::new(at.x, 0.0, at.z);
        clamped(Pose { position, rotation }, self.bounds())
    }
}

#[cfg(test)]
mod tests {
    use glam::Quat;

    use super::*;

    #[test]
    fn the_catalog_has_every_kind_and_its_entry() {
        assert_eq!(CATALOG.kinds.len(), ObstacleKind::ALL.len());
        assert_eq!(CATALOG.additions.len(), ObstacleKind::ALL.len());
        let entries = CATALOG.kinds.iter().zip(CATALOG.additions);
        for ((kind, addition), of) in entries.zip(ObstacleKind::ALL) {
            assert_eq!(*kind, of.object_kind(0));
            assert_eq!(CATALOG.group_of(addition), Some(0));
            assert_eq!(addition.kind, kind.name);
            assert_eq!(addition.label, of.addition().label);
        }
    }

    /// Files of levels have these names.
    #[test]
    fn the_names_in_level_files_do_not_change() {
        let names = ObstacleKind::ALL.map(|kind| kind.object_kind(3).name);
        assert_eq!(
            names,
            [
                "wall",
                "pillar",
                "ramp",
                "thin-pillar",
                "narrow-barrier",
                "low-block"
            ]
        );
    }

    #[test]
    fn a_kind_describes_itself() {
        for kind in ObstacleKind::ALL {
            let described = kind.object_kind(1);
            assert_eq!(ObstacleKind::of(&described), Some(kind));
            assert_eq!((described.called)(&Values::default()), kind.name());
            assert_eq!((described.bounds)(&Values::default()), kind.bounds());
            assert_eq!(described.group, 1);
            assert_eq!(kind.addition().label.to_lowercase(), kind.name());
            assert_eq!(kind.addition().kind, described.name);
            assert_eq!(kind.prop().half_extents, kind.half_extents());
        }
        let other = ObjectKind {
            name: "toy.block",
            ..ObstacleKind::Wall.object_kind(0)
        };
        assert_eq!(ObstacleKind::of(&other), None);
    }

    #[test]
    fn a_new_one_stands_on_the_ground_and_a_ramp_rises_along() {
        let at = Vec3::new(5.0, 7.0, -3.0);
        for kind in ObstacleKind::ALL {
            let pose = kind.new_pose(at, Vec3::NEG_Z);
            assert_eq!((pose.position.x, pose.position.z), (at.x, at.z));
            if kind != ObstacleKind::Ramp {
                assert_eq!(pose.position.y, kind.half_extents().y);
                assert_eq!(pose.rotation, Quat::IDENTITY);
            }
        }
        let up = ObstacleKind::Ramp.new_pose(at, Vec3::NEG_Z).rotation * Vec3::X;
        assert!(up.z < -0.9 && up.x.abs() < 1e-6, "{up}");
        assert!((up.y - RAMP_ANGLE_DEG.to_radians().sin()).abs() < 1e-6);
    }
}
