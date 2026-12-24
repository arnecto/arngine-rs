//! What the car scene brings into levels and the editor (`object::Catalog`): the car and the
//! obstacles, with their properties and limits.

use std::sync::OnceLock;

use engine::module::world::ObjectId;

use crate::car::launch::{Direction, Launch, MAX_SPEED_KMH, MAX_SPIN_DPS};
use crate::car::{CarId, Layout, MAX_CARS};
use crate::car_type::CarType;
use crate::scene_file;
use engine::module::object::{
    Addition, Catalog, Choice, Group, Mark, ObjectKind, Part, Property, PropertyKind, Section,
    Stands, Turns, Value, Values,
};
use engine::module::obstacle::{self, ObstacleKind};

// The properties of a car.
pub const TYPE: &str = "type";
pub const DRIVEN: &str = "driven";
pub const SPEED: &str = "speed_kmh";
pub const DIRECTION: &str = "direction";
pub const SPIN: &str = "spin_dps";

/// The name of the car's kind in level files.
const CAR_NAME: &str = "cars.car";

/// Indices into the groups of `catalog`.
const CARS: usize = 0;
const OBSTACLES: usize = 1;

const CAR_GROUP: Group = Group {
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
};

/// The groups, kinds and entries of the Add menu of the car scene, with a type and an
/// entry for each car of the list. Made at the first call and kept.
pub fn catalog() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(build_catalog)
}

/// What the cars alone add to the engine's scene: their group, kind and Add entries, and
/// the reader of older files. The obstacles are the engine's there.
pub fn module_catalog() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(|| {
        let full = catalog();
        Catalog {
            groups: &full.groups[..1],
            kinds: &full.kinds[..1],
            additions: &full.additions[..CarType::all().count()],
            older: full.older,
            objects: "car",
            keys: KEYS,
        }
    })
}

/// What the cars add to the status line: the driven car and the launch of the one that the
/// keys change, which is the selected one, else the driven one; both named when there are
/// several cars.
pub(crate) fn status(layout: &Layout, editing: bool, selected: Option<ObjectId>) -> String {
    let several = layout.cars.len() > 1;
    let name = |index: usize| {
        let car = &layout.cars[index];
        format!("{} {}", car.car_type.name(), car.number)
    };
    let driving = if several {
        let driven = name(layout.driven_index());
        let hint = if editing { "" } else { " (Tab switches)" };
        format!(" | driving {driven}{hint}")
    } else {
        String::new()
    };
    let target = target(layout, selected);
    let whose = match layout.index_of(target) {
        Some(index) if several => format!(" of {}", name(index)),
        _ => String::new(),
    };
    let launch = layout.car(target).map(|c| c.launch);
    let launch = launch.unwrap_or_default();
    let [pitch, roll, yaw] = launch.spin_dps;
    let spin = if launch.spin_dps == [0; 3] {
        String::new()
    } else {
        format!(", spin pitch {pitch} roll {roll} yaw {yaw} deg/s")
    };
    format!(
        "{driving} | launch{whose} {} km/h {}{spin}",
        launch.speed_kmh,
        launch.direction.name()
    )
}

/// The car whose launch the keys change: the selected one, else the driven one.
pub(crate) fn target(layout: &Layout, selected: Option<ObjectId>) -> CarId {
    let selected = selected.and_then(|id| layout.cars.iter().find(|c| c.id.object() == id));
    selected.map_or(layout.driven, |spawn| spawn.id)
}

/// `build_catalog` runs once, so what it leaks is bounded.
fn leaked<T>(items: Vec<T>) -> &'static [T] {
    Box::leak(items.into_boxed_slice())
}

fn build_catalog() -> Catalog {
    let choices = CarType::all().map(|car_type| Choice {
        name: car_type.name(),
        label: car_type.label(),
        hint: car_type.label(),
    });
    let additions = CarType::all()
        .map(adds_car)
        .chain(ObstacleKind::ALL.map(ObstacleKind::addition));
    // The car, then the obstacles in the order of `ObstacleKind::ALL`.
    let car = ObjectKind {
        name: CAR_NAME,
        group: CARS,
        turns: Turns::Free,
        stands: Stands::FreeSpot,
        sections: leaked(vec![
            vehicle_section(leaked(choices.collect())),
            LAUNCH_SECTION,
        ]),
        called: |values| car_type(values).name(),
        bounds: |values| car_type(values).bounds(),
    };
    let obstacles = ObstacleKind::ALL.map(|kind| kind.object_kind(OBSTACLES));
    Catalog {
        groups: leaked(vec![CAR_GROUP, obstacle::GROUP]),
        kinds: leaked(std::iter::once(car).chain(obstacles).collect()),
        additions: leaked(additions.collect()),
        older: Some(scene_file::read_older),
        objects: "obstacle or car",
        keys: KEYS,
    }
}

/// The keys that the car scene adds to the editor's.
const KEYS: &str = "Tab next car (run mode, several cars), +/- launch speed, \
T launch direction (of the selected car, else the driven one)";

fn adds_car(car_type: CarType) -> Addition {
    Addition {
        label: car_type.label(),
        kind: CAR_NAME,
        values: leaked(vec![(TYPE, Value::Choice(car_type.index()))]),
    }
}

/// `types` are in the order of the car list.
fn vehicle_section(types: &'static [Choice]) -> Section {
    let properties = vec![
        Property {
            name: TYPE,
            label: "Type",
            hint: "Car type",
            kind: PropertyKind::Choice(types),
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
    ];
    Section {
        title: "Vehicle",
        properties: leaked(properties),
    }
}

const LAUNCH_SECTION: Section = Section {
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
};

/// The kind of a car.
pub fn car_kind() -> &'static ObjectKind {
    &catalog().kinds[0]
}

/// The kind of an obstacle.
pub fn kind_of(kind: ObstacleKind) -> &'static ObjectKind {
    let index = ObstacleKind::ALL.iter().position(|&k| k == kind);
    &catalog().kinds[1 + index.unwrap_or(0)]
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
    CarType::from_index(index).unwrap_or_default()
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
        assert_eq!(types.len(), CarType::count());
        for (option, car_type) in types.iter().zip(CarType::all()) {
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
            assert_eq!(ObstacleKind::of(described), Some(kind));
            assert_eq!((described.called)(&Values::default()), kind.name());
            assert_eq!(described.name, kind.name().replace(' ', "-"));
        }
        assert_eq!(ObstacleKind::of(car_kind()), None);
        // The Add menu has every type and kind, under its name: the car types, then the
        // kinds of obstacle.
        let cars = CarType::all().map(|t| (CARS, t.name(), Some(t)));
        let obstacles = ObstacleKind::ALL.map(|kind| (OBSTACLES, kind.name(), None));
        let expected: Vec<_> = cars.chain(obstacles).collect();
        assert_eq!(catalog().additions.len(), expected.len());
        for (addition, (group, name, adds)) in catalog().additions.iter().zip(expected) {
            assert_eq!(catalog().group_of(addition), Some(group));
            assert_eq!(addition.label.to_lowercase(), name);
            let values = Values::new(addition.values.to_vec());
            assert_eq!(adds.map(|_| car_type(&values)), adds);
        }
    }

    #[test]
    fn the_values_of_a_car_say_what_it_is() {
        let thrown = Launch {
            speed_kmh: 70,
            direction: Direction::Back,
            spin_dps: [1, -2, 3],
        };
        let values = car_values(CarType::CROSSOVER, true, thrown);
        assert_eq!(car_type(&values), CarType::CROSSOVER);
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
