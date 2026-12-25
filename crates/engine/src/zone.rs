//! Named zones of a level: places without a body, for rules to ask about ("is the player on
//! the ramp?"). They are part of a level's layout and of nothing else: no step reads them
//! and no hash covers them. A game hears of who comes into one and leaves it
//! (`game::Event`).

use glam::Vec3;

use crate::base::Pose;
use crate::object::{Group, Mark};
use crate::world::{ObjectId, ObjectIds};

/// The most zones of a level.
pub(crate) const MAX_ZONES: usize = 64;
/// The longest name of a zone, in characters.
pub(crate) const MAX_NAME_CHARS: usize = 64;

/// The least and the greatest half size of a zone, in metres.
pub(crate) const HALF_EXTENTS: std::ops::RangeInclusive<f32> = 0.01..=100.0;

/// Whether `name` can be a zone's: 1 to `MAX_NAME_CHARS` characters, no control ones.
pub(crate) fn valid_name(name: &str) -> bool {
    (1..=MAX_NAME_CHARS).contains(&name.chars().count()) && !name.chars().any(char::is_control)
}

/// How the object list shows zones. A static: the editor knows a group by its address.
pub(crate) static GROUP: Group = Group {
    title: "ZONES",
    many: "zones",
    // A dashed square.
    icon: &[
        Mark::Line(&[[4.0, 9.0], [4.0, 4.0], [9.0, 4.0]]),
        Mark::Line(&[[15.0, 4.0], [20.0, 4.0], [20.0, 9.0]]),
        Mark::Line(&[[20.0, 15.0], [20.0, 20.0], [15.0, 20.0]]),
        Mark::Line(&[[9.0, 20.0], [4.0, 20.0], [4.0, 15.0]]),
    ],
    least: 0,
    most: MAX_ZONES,
    needed: "",
};

/// The space a zone takes up, in its own frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ZoneShape {
    Box { half_extents: Vec3 },
}

/// A zone.
#[derive(Clone, Debug, PartialEq)]
pub struct Zone {
    /// What rules call it by; no two zones of a level have the same.
    pub name: String,
    pub pose: Pose,
    pub shape: ZoneShape,
}

impl Zone {
    /// Minimum and maximum corner in its own frame.
    pub fn bounds(&self) -> [Vec3; 2] {
        let ZoneShape::Box { half_extents } = self.shape;
        [-half_extents, half_extents]
    }

    /// Whether a point of the world is in the zone or on its surface.
    pub fn contains(&self, point: Vec3) -> bool {
        let local = self.pose.rotation.inverse() * (point - self.pose.position);
        let ZoneShape::Box { half_extents } = self.shape;
        local.abs().cmple(half_extents).all()
    }
}

/// The zones of a running level, each with the id it has there, in the order of the file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Zones(Vec<(ObjectId, Zone)>);

impl Zones {
    /// `zones` (at most `MAX_ZONES`), with new ids.
    pub fn with_ids(zones: &[Zone], ids: &mut ObjectIds) -> Self {
        let zones = zones.iter().take(MAX_ZONES);
        Self(zones.map(|zone| (ids.issue(), zone.clone())).collect())
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = (ObjectId, &Zone)> + '_ {
        self.0.iter().map(|(id, zone)| (*id, zone))
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn get(&self, id: ObjectId) -> Option<&Zone> {
        self.iter().find(|&(of, _)| of == id).map(|(_, zone)| zone)
    }

    pub fn named(&self, name: &str) -> Option<&Zone> {
        self.iter()
            .map(|(_, zone)| zone)
            .find(|zone| zone.name == name)
    }

    pub(crate) fn id_of(&self, name: &str) -> Option<ObjectId> {
        let found = self.iter().find(|(_, zone)| zone.name == name);
        found.map(|(id, _)| id)
    }

    /// Adds a zone, under another name if its own is taken: "start" becomes "start 2".
    /// `None` if there is no room for one more.
    #[cfg(feature = "editor")]
    pub(crate) fn add(&mut self, mut zone: Zone, ids: &mut ObjectIds) -> Option<ObjectId> {
        if self.0.len() >= MAX_ZONES {
            return None;
        }
        if self.named(&zone.name).is_some() {
            zone.name = self.free_name(&zone.name)?;
        }
        let id = ids.issue();
        self.0.push((id, zone));
        Some(id)
    }

    /// `name` with the lowest number that no zone has; a number it has is replaced.
    #[cfg(feature = "editor")]
    fn free_name(&self, name: &str) -> Option<String> {
        let base = name
            .rsplit_once(' ')
            .filter(|(_, end)| end.parse::<u32>().is_ok());
        let base = base.map_or(name, |(base, _)| base);
        // One more number than there are zones: at least one is free.
        let names = (2..=MAX_ZONES + 2).map(|number| {
            let number = format!(" {number}");
            let kept = base.chars().take(MAX_NAME_CHARS - number.len());
            kept.chain(number.chars()).collect::<String>()
        });
        names.into_iter().find(|name| self.named(name).is_none())
    }

    /// The zone with this id, to change. The caller keeps names unique and sizes within
    /// `HALF_EXTENTS`.
    #[cfg(feature = "editor")]
    pub(crate) fn get_mut(&mut self, id: ObjectId) -> Option<&mut Zone> {
        let found = self.0.iter_mut().find(|(of, _)| *of == id);
        found.map(|(_, zone)| zone)
    }

    /// Puts a zone somewhere else. Returns whether there is one with this id.
    pub fn place(&mut self, id: ObjectId, pose: Pose) -> bool {
        let found = self.0.iter_mut().find(|(of, _)| *of == id);
        found.map(|(_, zone)| zone.pose = pose).is_some()
    }

    /// Takes a zone out. Returns whether there was one with this id.
    pub fn remove(&mut self, id: ObjectId) -> bool {
        let before = self.0.len();
        self.0.retain(|(of, _)| *of != id);
        self.0.len() < before
    }
}

#[cfg(test)]
mod tests {
    use glam::Quat;

    use super::*;

    #[test]
    fn a_turned_box_contains_what_is_in_it() {
        let zone = Zone {
            name: "ramp".to_string(),
            pose: Pose {
                position: Vec3::new(10.0, 1.0, 0.0),
                rotation: Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
            },
            shape: ZoneShape::Box {
                half_extents: Vec3::new(3.0, 1.0, 0.5),
            },
        };
        // A quarter turn: long along z, narrow along x.
        assert!(zone.contains(Vec3::new(10.4, 0.5, 2.9)));
        assert!(!zone.contains(Vec3::new(12.0, 0.5, 0.0)));
        assert!(!zone.contains(Vec3::new(10.0, 2.1, 0.0)));
    }
}
