//! A small scene for the tests of the editor and its panels: robots, of which one leads, and
//! blocks. It has nothing to do with cars, so the tests show what the base does for any
//! module.

use glam::{Quat, Vec3};

use super::{EditScene, Name, ObjectView, Spawn};
use crate::base::Pose;
use crate::level::LevelObject;
use crate::object::{
    Addition, CUBE_ICON, Catalog, Choice, Group, Mark, ObjectKind, Part, Property, PropertyKind,
    Section, Stands, Turns, Value, Values,
};
use crate::placement::{clamped, free_spot};
use crate::world::{ObjectId, PropLook, PropSpec, World};

/// The objects of the default scene.
pub(crate) const BLOCK: ObjectId = ObjectId::from_raw(1);
pub(crate) const POST: ObjectId = ObjectId::from_raw(2);
pub(crate) const ROBOT: ObjectId = ObjectId::from_raw(3);

/// Entries of the Add menu.
pub(crate) const ADD_SMALL: usize = 0;
pub(crate) const ADD_LARGE: usize = 1;
pub(crate) const ADD_BLOCK: usize = 2;
pub(crate) const ADD_POST: usize = 3;

pub(crate) const MOST_ROBOTS: usize = 4;
pub(crate) const MOST_BLOCKS: usize = 32;

pub(crate) const BLOCK_HALF: Vec3 = Vec3::new(0.5, 1.5, 8.0);
const POST_HALF: Vec3 = Vec3::new(0.4, 2.0, 0.4);

/// Of a small and of a large robot, whose origin is not in the middle of their height.
const ROBOTS: [[Vec3; 2]; 2] = [
    [Vec3::new(-2.2, -0.8, -0.9), Vec3::new(2.2, 0.6, 0.9)],
    [Vec3::new(-2.3, -0.8, -0.9), Vec3::new(2.3, 0.9, 0.9)],
];

pub(crate) static CATALOG: Catalog = Catalog {
    groups: &[
        Group {
            title: "ROBOTS",
            many: "robots",
            icon: &[Mark::Circle([12.0, 12.0], 8.0)],
            least: 1,
            most: MOST_ROBOTS,
            needed: "The last robot stays.",
        },
        Group {
            title: "BLOCKS",
            many: "blocks",
            icon: CUBE_ICON,
            least: 0,
            most: MOST_BLOCKS,
            needed: "",
        },
    ],
    kinds: &[
        ObjectKind {
            name: "toy.robot",
            group: 0,
            turns: Turns::Free,
            stands: Stands::FreeSpot,
            sections: ROBOT_SECTIONS,
            called: |values| ["small robot", "large robot"][values.choice("size")],
            bounds: |values| ROBOTS[values.choice("size")],
        },
        ObjectKind {
            name: "toy.block",
            group: 1,
            turns: Turns::Yaw,
            stands: Stands::AtPoint,
            sections: &[],
            called: |_| "block",
            bounds: |_| [-BLOCK_HALF, BLOCK_HALF],
        },
        ObjectKind {
            name: "toy.post",
            group: 1,
            turns: Turns::Yaw,
            stands: Stands::AtPoint,
            sections: &[],
            called: |_| "post",
            bounds: |_| [-POST_HALF, POST_HALF],
        },
    ],
    additions: &[
        Addition {
            label: "Small robot",
            kind: "toy.robot",
            values: &[],
        },
        Addition {
            label: "Large robot",
            kind: "toy.robot",
            values: &[("size", Value::Choice(1))],
        },
        Addition {
            label: "Block",
            kind: "toy.block",
            values: &[],
        },
        Addition {
            label: "Post",
            kind: "toy.post",
            values: &[],
        },
    ],
    older: None,
    objects: "robot or block",
    keys: "L let another lead",
};

const ROBOT_SECTIONS: &[Section] = &[
    Section {
        title: "Body",
        properties: &[
            Property {
                name: "size",
                label: "Size",
                hint: "",
                kind: PropertyKind::Choice(&[
                    Choice {
                        name: "small",
                        label: "S",
                        hint: "",
                    },
                    Choice {
                        name: "large",
                        label: "L",
                        hint: "",
                    },
                ]),
                default: Value::Choice(0),
            },
            Property {
                name: "leads",
                label: "",
                hint: "",
                kind: PropertyKind::OnlyOne {
                    take: "Let it lead",
                    taken: "It leads",
                    tag: "leads",
                },
                default: Value::Flag(false),
            },
        ],
    },
    Section {
        title: "Work",
        properties: &[
            Property {
                name: "speed",
                label: "Speed",
                hint: "",
                kind: PropertyKind::Integer {
                    least: 0,
                    most: 150,
                    drag: 1.0,
                },
                default: Value::Integer(0),
            },
            Property {
                name: "arms",
                label: "Arms",
                hint: "",
                kind: PropertyKind::Integers {
                    least: -90,
                    most: 90,
                    drag: 1.0,
                    parts: [
                        Part {
                            letter: "L",
                            hint: "",
                        },
                        Part {
                            letter: "M",
                            hint: "",
                        },
                        Part {
                            letter: "R",
                            hint: "",
                        },
                    ],
                },
                default: Value::Integers([0; 3]),
            },
        ],
    },
];

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Item {
    pub id: ObjectId,
    pub object: LevelObject,
}

/// See the module's description. Nothing in it moves by itself: where an object is, the
/// layout has it.
pub(crate) struct Toy {
    pub layout: Vec<Item>,
    pub world: World,
    /// How often an object was placed.
    pub placed: u32,
    /// How often the scene was set in motion.
    pub begun: u32,
}

fn default_layout() -> Vec<Item> {
    let item = |id, kind: usize, position, rotation| Item {
        id,
        object: LevelObject {
            kind: &CATALOG.kinds[kind],
            number: 1,
            pose: Pose { position, rotation },
            values: defaults(&CATALOG.kinds[kind]),
        },
    };
    let half_turn = Quat::from_xyzw(0.0, 1.0, 0.0, 0.0);
    let mut robot = item(ROBOT, 0, Vec3::new(50.0, 0.8, 0.0), half_turn);
    robot.object.values.set("leads", Value::Flag(true));
    vec![
        robot,
        item(BLOCK, 1, Vec3::new(-0.5, 1.5, 0.0), Quat::IDENTITY),
        item(POST, 2, Vec3::new(3.0, 2.0, -4.5), Quat::IDENTITY),
    ]
}

fn defaults(kind: &ObjectKind) -> Values {
    let values = kind.properties().map(|p| (p.name, p.default));
    Values::new(values.collect())
}

impl Default for Toy {
    fn default() -> Self {
        let ground = PropSpec {
            half_extents: Vec3::new(100.0, 0.5, 100.0),
            friction: 0.5,
            restitution: 0.0,
            look: PropLook::plain([0.5; 3]),
        };
        let mut world = World::new(ground, Vec3::new(0.0, -0.5, 0.0));
        world.ids.use_up(ROBOT);
        Self {
            layout: default_layout(),
            world,
            placed: 0,
            begun: 0,
        }
    }
}

impl Toy {
    fn item(&mut self, id: ObjectId) -> Option<&mut Item> {
        self.layout.iter_mut().find(|item| item.id == id)
    }
}

impl EditScene for Toy {
    type Layout = Vec<Item>;

    fn catalog(&self) -> &'static Catalog {
        &CATALOG
    }

    fn world(&self) -> &World {
        &self.world
    }

    fn world_mut(&mut self) -> &mut World {
        &mut self.world
    }

    fn layout(&self) -> &Vec<Item> {
        &self.layout
    }

    fn set_layout(&mut self, layout: &Vec<Item>) {
        self.layout.clone_from(layout);
    }

    fn objects(&self) -> impl Iterator<Item = ObjectView<'_>> {
        let view = |item: &Item| {
            let LevelObject { kind, number, .. } = item.object;
            ObjectView {
                id: item.id,
                name: Name::Numbered((kind.called)(&item.object.values), number),
                group: &CATALOG.groups[kind.group],
                turns: kind.turns,
                sections: kind.sections,
                pose: item.object.pose,
                bounds: (kind.bounds)(&item.object.values),
            }
        };
        self.layout.iter().map(view)
    }

    fn value(&self, id: ObjectId, property: &str) -> Option<Value> {
        let item = self.layout.iter().find(|item| item.id == id)?;
        item.object.values.get(property)
    }

    fn set_value(&mut self, id: ObjectId, property: &str, value: Value) {
        if property == "leads" {
            for item in &mut self.layout {
                let leads = Value::Flag(item.id == id);
                item.object.values.set("leads", leads);
            }
        } else if let Some(Item { object, .. }) = self.item(id) {
            object.values.set(property, value);
            object.pose = clamped(object.pose, (object.kind.bounds)(&object.values));
        }
    }

    fn place(&mut self, id: ObjectId, pose: Pose) {
        self.placed += 1;
        if let Some(item) = self.item(id) {
            item.object.pose = pose;
        }
    }

    fn add(&mut self, addition: usize, spawn: Spawn) -> Option<ObjectId> {
        let entry = CATALOG.additions.get(addition)?;
        let kind = CATALOG.kind(entry.kind)?;
        let mut values = defaults(kind);
        for &(name, value) in entry.values {
            values.set(name, value);
        }
        let bounds = (kind.bounds)(&values);
        let pose = Pose {
            position: Vec3::new(spawn.at.x, 0.0, spawn.at.z),
            rotation: Quat::IDENTITY,
        };
        let taken = self.objects().map(|object| (object.pose, object.bounds));
        let taken: Vec<_> = taken.collect();
        let pose = match kind.group {
            0 => free_spot(taken.into_iter(), pose, bounds),
            _ => clamped(pose, bounds),
        };
        let same = self.layout.iter().filter(|item| item.object.kind == kind);
        let number = same.map(|item| item.object.number).max().unwrap_or(0) + 1;
        let id = self.world.ids.issue();
        // The robots first, as the object list has them.
        let robots = self.layout.iter().filter(|i| i.object.kind.group == 0);
        let index = match kind.group {
            0 => robots.count(),
            _ => self.layout.len(),
        };
        let object = LevelObject {
            kind,
            number,
            pose,
            values,
        };
        self.layout.insert(index, Item { id, object });
        Some(id)
    }

    fn object_copy(&self, id: ObjectId) -> Option<LevelObject> {
        let item = self.layout.iter().find(|item| item.id == id)?;
        Some(item.object.clone())
    }

    fn insert_copy(&mut self, object: &LevelObject) -> Option<ObjectId> {
        let mut object = object.clone();
        if object.kind.property("leads").is_some() {
            object.values.set("leads", Value::Flag(false));
        }
        let same = self.layout.iter().filter(|i| i.object.kind == object.kind);
        object.number = same.map(|item| item.object.number).max().unwrap_or(0) + 1;
        let id = self.world.ids.issue();
        let robots = self.layout.iter().filter(|i| i.object.kind.group == 0);
        let index = match object.kind.group {
            0 => robots.count(),
            _ => self.layout.len(),
        };
        self.layout.insert(index, Item { id, object });
        Some(id)
    }

    fn remove(&mut self, id: ObjectId) -> bool {
        let before = self.layout.len();
        self.layout.retain(|item| item.id != id);
        self.layout.len() < before
    }

    fn capture(&self) -> Vec<LevelObject> {
        self.layout.iter().map(|item| item.object.clone()).collect()
    }

    fn load(&mut self, objects: &[LevelObject]) {
        let ids = &mut self.world.ids;
        let items = objects.iter().map(|object| Item {
            id: ids.issue(),
            object: object.clone(),
        });
        self.layout = items.collect();
    }

    fn restore_default(&mut self) {
        self.layout = default_layout();
        self.world.passive = Default::default();
    }

    fn reset(&mut self) {}

    fn begin(&mut self) {
        self.begun += 1;
    }

    fn centre(&self) -> Vec3 {
        self.layout[0].object.pose.position
    }

    fn status(&self, _editing: bool, _selected: Option<ObjectId>) -> String {
        " | toy".to_string()
    }
}
