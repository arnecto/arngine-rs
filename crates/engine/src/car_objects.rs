//! What the car scene brings into levels and the editor (`object::Catalog`): the car and the
//! obstacles, with their properties and limits.

use glam::Vec3;

use crate::car::launch::{Direction, Launch, MAX_SPEED_KMH, MAX_SPIN_DPS};
use crate::car::{MAX_CARS, MAX_OBSTACLES, ObstacleKind};
use crate::car_type::CarType;
use crate::object::{
    Addition, CUBE_ICON, Catalog, Choice, Group, Mark, ObjectKind, Part, Property, PropertyKind,
    Section, Turns, Value, Values,
};
use crate::scene_file;

// The properties of a car.
pub const TYPE: &str = "type";
pub const DRIVEN: &str = "driven";
pub const SPEED: &str = "speed_kmh";
pub const DIRECTION: &str = "direction";
pub const SPIN: &str = "spin_dps";

/// Indices into `CATALOG.groups`.
const CARS: usize = 0;
const OBSTACLES: usize = 1;

/// The groups, kinds and entries of the Add menu of the car scene.
pub static CATALOG: Catalog = Catalog {
    groups: &[
        Group {
            title: "CARS",
            many: "cars",
            icon: &[
                Mark::Closed(&[
                    [4.0, 16.0],
                    [4.0, 12.0],
                    [6.0, 7.0],
                    [18.0, 7.0],
                    [20.0, 12.0],
                    [20.0, 16.0],
                ]),
                Mark::Line(&[[4.0, 12.0], [20.0, 12.0]]),
                Mark::Line(&[[7.0, 16.0], [7.0, 18.0]]),
                Mark::Line(&[[17.0, 16.0], [17.0, 18.0]]),
            ],
            least: 1,
            most: MAX_CARS,
            needed: "The last car cannot be deleted.",
        },
        Group {
            title: "OBSTACLES",
            many: "obstacles",
            icon: CUBE_ICON,
            least: 0,
            most: MAX_OBSTACLES,
            needed: "",
        },
    ],
    kinds: &KINDS,
    additions: &[
        adds_car("Sedan"),
        adds_car("Crossover"),
        adds_obstacle("Wall"),
        adds_obstacle("Pillar"),
        adds_obstacle("Ramp"),
        adds_obstacle("Thin pillar"),
        adds_obstacle("Narrow barrier"),
        adds_obstacle("Low block"),
    ],
    older: Some(scene_file::read_older),
    keys: KEYS,
};

/// The keys of the editor, for the stderr line.
const KEYS: &str = "E edit/resume, Enter start with launch, R restore edited layout, \
Backspace default scene, Tab next car (run mode, several cars), +/- launch speed, T launch direction (of the selected car, else the driven one); in edit mode: left click/drag \
select and move, H hide or show the editor panels, 1/2/3 select, move and rotate tool (the gizmo drags along or round one axis), Delete removes the selected obstacle or car, Ctrl+Z undo, Ctrl+Y or \
Ctrl+Shift+Z redo, Ctrl+S save the scene file; camera: W/A/S/D fly, Space up, Ctrl down, Shift faster, right drag look, \
wheel forward/back, C centre on selection; Up/Down height, Left/Right yaw, Z/X roll, \
F/V pitch";

const fn adds_car(label: &'static str) -> Addition {
    Addition { label, group: CARS }
}

const fn adds_obstacle(label: &'static str) -> Addition {
    Addition {
        label,
        group: OBSTACLES,
    }
}

/// What an entry of the Add menu adds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Added {
    Car(CarType),
    Obstacle(ObstacleKind),
}

impl Added {
    /// By the index into `CATALOG.additions`: the car types, then the kinds of obstacle.
    pub fn from_index(index: usize) -> Option<Self> {
        let types = CarType::ALL.len();
        match index.checked_sub(types) {
            None => CarType::ALL.get(index).copied().map(Self::Car),
            Some(index) => ObstacleKind::ALL.get(index).copied().map(Self::Obstacle),
        }
    }
}

/// The car, then the obstacles in the order of `ObstacleKind::ALL`.
static KINDS: [ObjectKind; 1 + ObstacleKind::ALL.len()] = [
    ObjectKind {
        name: "cars.car",
        group: CARS,
        turns: Turns::Free,
        sections: CAR_SECTIONS,
        called: |values| car_type(values).name(),
        bounds: |values| car_type(values).bounds(),
    },
    obstacle(
        "wall",
        |_| ObstacleKind::Wall.name(),
        |_| obstacle_bounds(ObstacleKind::Wall),
    ),
    obstacle(
        "pillar",
        |_| ObstacleKind::Pillar.name(),
        |_| obstacle_bounds(ObstacleKind::Pillar),
    ),
    obstacle(
        "ramp",
        |_| ObstacleKind::Ramp.name(),
        |_| obstacle_bounds(ObstacleKind::Ramp),
    ),
    obstacle(
        "thin-pillar",
        |_| ObstacleKind::ThinPillar.name(),
        |_| obstacle_bounds(ObstacleKind::ThinPillar),
    ),
    obstacle(
        "narrow-barrier",
        |_| ObstacleKind::NarrowBarrier.name(),
        |_| obstacle_bounds(ObstacleKind::NarrowBarrier),
    ),
    obstacle(
        "low-block",
        |_| ObstacleKind::LowBlock.name(),
        |_| obstacle_bounds(ObstacleKind::LowBlock),
    ),
];

const fn obstacle(
    name: &'static str,
    called: fn(&Values) -> &'static str,
    bounds: fn(&Values) -> [Vec3; 2],
) -> ObjectKind {
    ObjectKind {
        name,
        group: OBSTACLES,
        turns: Turns::Yaw,
        sections: &[],
        called,
        bounds,
    }
}

const CAR_SECTIONS: &[Section] = &[
    Section {
        title: "Vehicle",
        properties: &[
            // In the order of `CarType::ALL`.
            Property {
                name: TYPE,
                label: "Type",
                hint: "Car type",
                kind: PropertyKind::Choice(&[
                    Choice {
                        name: "sedan",
                        label: "Sedan",
                        hint: "Sedan",
                    },
                    Choice {
                        name: "crossover",
                        label: "Crossover",
                        hint: "Crossover",
                    },
                ]),
                default: Value::Choice(0),
            },
            Property {
                name: DRIVEN,
                label: "",
                hint: "",
                kind: PropertyKind::OnlyOne {
                    take: "Drive this car",
                    taken: "This is the driven car",
                    tag: "driven",
                },
                default: Value::Flag(false),
            },
        ],
    },
    Section {
        title: "Launch",
        properties: &[
            Property {
                name: SPEED,
                label: "Speed, km/h",
                hint: "Launch speed",
                kind: PropertyKind::Integer {
                    least: 0,
                    most: MAX_SPEED_KMH as i32,
                    drag: 1.0,
                },
                default: Value::Integer(0),
            },
            // In the order of `Direction::ALL`.
            Property {
                name: DIRECTION,
                label: "Direction",
                hint: "Launch direction",
                kind: PropertyKind::Choice(&[
                    Choice {
                        name: "forward",
                        label: "Fwd",
                        hint: "forward",
                    },
                    Choice {
                        name: "right",
                        label: "Right",
                        hint: "to its right",
                    },
                    Choice {
                        name: "back",
                        label: "Back",
                        hint: "backwards",
                    },
                    Choice {
                        name: "left",
                        label: "Left",
                        hint: "to its left",
                    },
                ]),
                default: Value::Choice(0),
            },
            // As in `launch::Spin`.
            Property {
                name: SPIN,
                label: "Spin, \u{b0}/s",
                hint: "Launch spin, degrees per second",
                kind: PropertyKind::Integers {
                    least: -MAX_SPIN_DPS,
                    most: MAX_SPIN_DPS,
                    drag: 5.0,
                    parts: [
                        Part {
                            letter: "P",
                            hint: "Spin pitch, \u{b0}/s: launch spin about the car's side axis; \
                                   + raises the nose",
                        },
                        Part {
                            letter: "R",
                            hint: "Spin roll, \u{b0}/s: launch spin about the car's length; \
                                   + rolls to the right",
                        },
                        Part {
                            letter: "Y",
                            hint: "Spin yaw, \u{b0}/s: launch spin about the car's vertical; \
                                   + turns to the left",
                        },
                    ],
                },
                default: Value::Integers([0; 3]),
            },
        ],
    },
];

/// The kind of a car.
pub fn car_kind() -> &'static ObjectKind {
    &KINDS[0]
}

/// The kind of an obstacle.
pub fn kind_of(kind: ObstacleKind) -> &'static ObjectKind {
    let index = ObstacleKind::ALL.iter().position(|&k| k == kind);
    &KINDS[1 + index.unwrap_or(0)]
}

/// The obstacle that `kind` is; `None` for the car.
pub fn obstacle_of(kind: &ObjectKind) -> Option<ObstacleKind> {
    let index = KINDS[1..].iter().position(|k| k == kind)?;
    ObstacleKind::ALL.get(index).copied()
}

/// Minimum and maximum corner of an obstacle in its own frame.
pub fn obstacle_bounds(kind: ObstacleKind) -> [Vec3; 2] {
    let half = kind.shape().half_extents;
    [-half, half]
}

/// The values of a car.
pub fn car_values(car_type: CarType, driven: bool, launch: Launch) -> Values {
    let value = |name| (name, car_value(name, car_type, driven, launch));
    Values::new([TYPE, DRIVEN, SPEED, DIRECTION, SPIN].map(value).to_vec())
}

/// One value of a car. `name` is one of the constants above.
pub fn car_value(name: &str, car_type: CarType, driven: bool, launch: Launch) -> Value {
    match name {
        TYPE => Value::Choice(car_type.index()),
        DRIVEN => Value::Flag(driven),
        // At most `MAX_SPEED_KMH`.
        SPEED => Value::Integer(launch.speed_kmh as i32),
        DIRECTION => {
            let index = Direction::ALL.iter().position(|&d| d == launch.direction);
            Value::Choice(index.unwrap_or(0))
        }
        _ => Value::Integers(launch.spin_dps),
    }
}

pub fn car_type(values: &Values) -> CarType {
    let index = values.choice(TYPE);
    CarType::ALL.get(index).copied().unwrap_or_default()
}

pub fn launch(values: &Values) -> Launch {
    let direction = Direction::ALL.get(values.choice(DIRECTION));
    Launch {
        speed_kmh: values.integer(SPEED).unsigned_abs(),
        direction: direction.copied().unwrap_or_default(),
        spin_dps: values.integers(SPIN),
    }
    .limited()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_catalog_fits_the_types_it_describes() {
        let choices = |name: &str| match car_kind().property(name).map(|p| &p.kind) {
            Some(PropertyKind::Choice(options)) => *options,
            _ => panic!("{name} is a choice"),
        };
        let types = choices(TYPE);
        assert_eq!(types.len(), CarType::ALL.len());
        for (option, car_type) in types.iter().zip(CarType::ALL) {
            assert_eq!(
                (option.name, option.label),
                (car_type.name(), car_type.label())
            );
        }
        let directions = choices(DIRECTION);
        assert_eq!(directions.len(), Direction::ALL.len());
        for (option, direction) in directions.iter().zip(Direction::ALL) {
            assert_eq!(option.hint, direction.name());
        }
        for kind in ObstacleKind::ALL {
            let described = kind_of(kind);
            assert_eq!(obstacle_of(described), Some(kind));
            assert_eq!((described.called)(&Values::default()), kind.name());
            assert_eq!(described.name, kind.name().replace(' ', "-"));
        }
        assert_eq!(obstacle_of(car_kind()), None);
        // The Add menu has every type and kind, under its name.
        for (index, addition) in CATALOG.additions.iter().enumerate() {
            let (group, name) = match Added::from_index(index) {
                Some(Added::Car(car_type)) => (CARS, car_type.name()),
                Some(Added::Obstacle(kind)) => (OBSTACLES, kind.name()),
                None => panic!("{} adds nothing", addition.label),
            };
            assert_eq!(addition.group, group);
            assert_eq!(addition.label.to_lowercase(), name);
        }
        let count = CarType::ALL.len() + ObstacleKind::ALL.len();
        assert_eq!(CATALOG.additions.len(), count);
        assert_eq!(Added::from_index(count), None);
    }

    #[test]
    fn the_values_of_a_car_say_what_it_is() {
        let thrown = Launch {
            speed_kmh: 70,
            direction: Direction::Back,
            spin_dps: [1, -2, 3],
        };
        let values = car_values(CarType::Crossover, true, thrown);
        assert_eq!(car_type(&values), CarType::Crossover);
        assert_eq!(launch(&values), thrown);
        assert!(values.flag(DRIVEN));
        for property in car_kind().properties() {
            let value = values.get(property.name).expect("each has a value");
            assert_eq!(property.limited(value), value, "{}", property.name);
        }
        let plain = car_values(CarType::default(), false, Launch::default());
        for property in car_kind().properties() {
            assert_eq!(plain.get(property.name), Some(property.default));
        }
    }
}
