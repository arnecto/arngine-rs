//! Which object or zone of a level belongs under which. Only the editor gives this a
//! meaning: it lists a child under its parent and moves it with the parent. Positions stay
//! in the world's frame, no step reads a link and no hash covers one, so in play every
//! object is on its own. Like the zones, the links are part of a level's layout.
//!
//! A level file names a parent as the object list does ("wall 2"), a zone as
//! `zone:<name>`.

use crate::log;
use crate::world::ObjectId;

/// What a level file puts before the name of a zone.
const ZONE_PREFIX: &str = "zone:";

/// The name that a level file has for the zone `name`.
pub(crate) fn zone_key(name: &str) -> String {
    format!("{ZONE_PREFIX}{name}")
}

/// One link of a level, by the names its file has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub child: String,
    pub parent: String,
}

/// The links of a running level by id: child and parent, in the order of the children.
/// Never in a circle.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Parents(Vec<(ObjectId, ObjectId)>);

impl Parents {
    #[cfg(any(feature = "editor", test))]
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn find(&self, child: ObjectId) -> Result<usize, usize> {
        self.0.binary_search_by_key(&child, |&(child, _)| child)
    }

    pub(crate) fn get(&self, child: ObjectId) -> Option<ObjectId> {
        self.find(child).ok().map(|at| self.0[at].1)
    }

    /// Child and parent of every link.
    #[cfg(feature = "editor")]
    pub(crate) fn iter(&self) -> impl Iterator<Item = (ObjectId, ObjectId)> + '_ {
        self.0.iter().copied()
    }

    /// Whether one of `roots` is above `id`, however far.
    pub(crate) fn is_under(&self, id: ObjectId, roots: &[ObjectId]) -> bool {
        let mut at = id;
        while let Some(parent) = self.get(at) {
            if roots.contains(&parent) {
                return true;
            }
            at = parent;
        }
        false
    }

    /// Puts `child` under `parent`, or under nothing. Returns `false`, and changes
    /// nothing, if that would close a circle.
    pub(crate) fn set(&mut self, child: ObjectId, parent: Option<ObjectId>) -> bool {
        if parent.is_some_and(|parent| parent == child || self.is_under(parent, &[child])) {
            return false;
        }
        match (self.find(child), parent) {
            (Ok(at), Some(parent)) => self.0[at].1 = parent,
            (Ok(at), None) => {
                self.0.remove(at);
            }
            (Err(at), Some(parent)) => self.0.insert(at, (child, parent)),
            (Err(_), None) => {}
        }
        true
    }

    /// Drops the links of objects that were removed. Their children go to the nearest
    /// parent above them that stayed.
    #[cfg(feature = "editor")]
    pub(crate) fn forget(&mut self, removed: &[ObjectId]) {
        let moved: Vec<(ObjectId, ObjectId)> = self
            .0
            .iter()
            .filter(|(child, _)| !removed.contains(child))
            .filter_map(|&(child, mut parent)| {
                while removed.contains(&parent) {
                    parent = self.get(parent)?;
                }
                Some((child, parent))
            })
            .collect();
        self.0 = moved;
    }

    /// The links of a level file for a world whose objects and zones are `named`. A link
    /// of something that is not there is left out.
    pub(crate) fn resolve(links: &[Link], named: &[(ObjectId, String)]) -> Self {
        let id = |name: &str| {
            let found = named.iter().find(|(_, known)| known == name);
            found.map(|&(id, _)| id)
        };
        let mut parents = Self::default();
        for link in links {
            if let (Some(child), Some(parent)) = (id(&link.child), id(&link.parent))
                && !parents.set(child, Some(parent))
            {
                log::warning(
                    "level",
                    format_args!("{}: its parent closes a circle", link.child),
                );
            }
        }
        parents
    }

    /// The links by name, in the order of `named`.
    #[cfg(feature = "editor")]
    pub(crate) fn links(&self, named: &[(ObjectId, String)]) -> Vec<Link> {
        let name = |id| {
            let found = named.iter().find(|&&(known, _)| known == id);
            found.map(|(_, name)| name)
        };
        let links = named.iter().filter_map(|(id, child)| {
            Some(Link {
                child: child.clone(),
                parent: name(self.get(*id)?)?.clone(),
            })
        });
        links.collect()
    }
}

#[cfg(test)]
mod tests {
    use glam::Vec3;

    use super::*;
    use crate::base::Pose;
    use crate::level::Level;
    use crate::obstacle;
    use crate::scene::Scene;

    /// A wall, a pillar and a zone; with `parents` as the file text of each.
    fn text(wall: &str, pillar: &str, zone: &str) -> String {
        format!(
            r#"{{ "version": 3, "objects": [
  {{ "kind": "wall", "number": 1, "position": [0.0, 1.5, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0]{wall} }},
  {{ "kind": "pillar", "number": 1, "position": [5.0, 2.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0]{pillar} }}
], "zones": [
  {{ "name": "finish", "shape": "box", "half_extents": [2.0, 1.0, 4.0],
     "position": [9.0, 1.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0]{zone} }}
] }}"#
        )
    }

    fn read(text: &str) -> Level {
        Level::from_json(text, &obstacle::CATALOG).expect("loads")
    }

    fn link(child: &str, parent: &str) -> Link {
        Link {
            child: child.to_string(),
            parent: parent.to_string(),
        }
    }

    #[test]
    fn parents_are_written_and_read_back_and_left_out_where_there_are_none() {
        let flat = read(&text("", "", ""));
        assert!(flat.parents.is_empty());
        assert!(!flat.to_json().expect("written").contains("parent"));

        let tree = read(&text(
            r#", "parent": "zone:finish""#,
            r#", "parent": "wall 1""#,
            "",
        ));
        assert_eq!(
            tree.parents,
            [link("wall 1", "zone:finish"), link("pillar 1", "wall 1")]
        );
        assert_eq!(read(&tree.to_json().expect("written")), tree);
        let under = read(&text("", "", r#", "parent": "pillar 1""#));
        assert_eq!(under.parents, [link("zone:finish", "pillar 1")]);
        assert_eq!(read(&under.to_json().expect("written")), under);
    }

    #[test]
    fn a_bad_parent_is_dropped_and_the_level_loads() {
        for bad in ["wall 7", "wall 1", "zone:start", ""] {
            let level = read(&text(&format!(r#", "parent": "{bad}""#), "", ""));
            assert!(level.parents.is_empty(), "{bad}");
            assert_eq!(level.objects.len(), 2);
        }
        // Of a circle, the link that closes it.
        let level = read(&text(
            r#", "parent": "pillar 1""#,
            r#", "parent": "zone:finish""#,
            r#", "parent": "wall 1""#,
        ));
        assert_eq!(
            level.parents,
            [link("wall 1", "pillar 1"), link("pillar 1", "zone:finish")]
        );
    }

    #[test]
    fn parents_change_nothing_in_a_run() {
        let flat = read(&text("", "", ""));
        let tree = read(&text(
            "",
            r#", "parent": "wall 1""#,
            r#", "parent": "pillar 1""#,
        ));
        let run = |level: &Level| {
            let mut scene = Scene::new();
            scene.load(level);
            for _ in 0..30 {
                scene.advance();
            }
            scene
        };
        let (flat, tree) = (run(&flat), run(&tree));
        assert_eq!(flat.state_hash(), tree.state_hash());
        let ids = |scene: &Scene| -> Vec<_> {
            scene.world().props().iter().map(|prop| prop.id()).collect()
        };
        assert_eq!(ids(&flat), ids(&tree));
        assert_eq!(flat.world().passive.parents, Parents::default());
        assert!(!tree.world().passive.parents.is_empty());
        // In play a parent that is moved leaves its child.
        let mut tree = tree;
        let wall = tree.object("wall 1").expect("there");
        let pillar = tree.object("pillar 1").expect("there");
        let before = tree.pose(pillar);
        tree.place(
            wall,
            Pose {
                position: Vec3::new(-3.0, 1.5, 0.0),
                rotation: glam::Quat::IDENTITY,
            },
        );
        assert_eq!(tree.pose(pillar), before);
    }
}
