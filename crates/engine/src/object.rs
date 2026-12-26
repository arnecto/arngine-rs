//! The kinds of object that a module brings into levels and the editor, described as data:
//! what they are called in files, how they turn, what properties they have. The level
//! format (`level`) reads, checks and writes objects by this description, and the editor
//! lists, adds and shows them by it, so a module writes no file and no UI code for them.
//! No UI types.

use std::sync::Arc;

use glam::{Quat, Vec3};

use crate::level::{Draft, LevelError};
use crate::placement::facing;

/// The numbers that tell objects of one name apart run from 1 to this.
pub(crate) const MAX_NUMBER: u32 = 9999;

/// Everything a module brings.
#[derive(Debug)]
pub struct Catalog {
    /// In the order of the object list.
    pub groups: &'static [Group],
    pub kinds: &'static [ObjectKind],
    /// The entries of the Add menu, those of one group next to each other.
    pub additions: &'static [Addition],
    /// Reads level files of the versions the module wrote before the present format, by
    /// version and text; `None` for a version it does not know.
    pub older: Option<OlderReader>,
    /// What one of the objects is called in a sentence: "robot or block".
    pub objects: &'static str,
    /// The keys that the program adds to those of the editor (`editor::keys`), in one line;
    /// may be empty.
    pub keys: &'static str,
}

/// Joins the catalogs of a scene, those of the modules and then the engine's: groups,
/// kinds and Add entries in this order. `objects` is joined with " or ", the engine's
/// first, and `keys` with ", ". One catalog alone is itself; else the result is made once
/// and leaked. An error for two kinds of one name or two readers of older files.
///
/// Groups are told apart by address, so only the joined catalog may be used afterwards.
pub(crate) fn join(parts: &[&'static Catalog]) -> Result<&'static Catalog, String> {
    if let [only] = parts {
        return Ok(only);
    }
    let mut groups = Vec::new();
    let mut kinds: Vec<ObjectKind> = Vec::new();
    let mut additions = Vec::new();
    let mut older = None;
    for part in parts {
        for kind in part.kinds {
            if kinds.iter().any(|known| known == kind) {
                return Err(format!("two modules have a kind \"{}\"", kind.name));
            }
            kinds.push(ObjectKind {
                group: kind.group + groups.len(),
                ..*kind
            });
        }
        groups.extend_from_slice(part.groups);
        additions.extend_from_slice(part.additions);
        if part.older.is_some() && std::mem::replace(&mut older, part.older).is_some() {
            return Err("two modules read level files of older versions".to_string());
        }
    }
    // The engine's is the last part.
    let mut engine_first: Vec<&str> = parts.iter().map(|part| part.objects).collect();
    engine_first.rotate_right(1);
    let keys: Vec<&str> = parts
        .iter()
        .map(|part| part.keys)
        .filter(|keys| !keys.is_empty())
        .collect();
    Ok(Box::leak(Box::new(Catalog {
        groups: groups.leak(),
        kinds: kinds.leak(),
        additions: additions.leak(),
        older,
        objects: engine_first.join(" or ").leak(),
        keys: keys.join(", ").leak(),
    })))
}

/// See `Catalog::older`.
pub type OlderReader = fn(u64, &str) -> Option<Result<Draft, LevelError>>;

impl Catalog {
    /// The kind called `name` in level files.
    pub fn kind(&self, name: &str) -> Option<&'static ObjectKind> {
        self.kinds.iter().find(|kind| kind.name == name)
    }

    /// The index into `groups` of what `addition` adds, which its kind says.
    pub fn group_of(&self, addition: &Addition) -> Option<usize> {
        self.kind(addition.kind).map(|kind| kind.group)
    }
}

/// Kinds that are listed, counted and limited together.
#[derive(Clone, Copy, Debug)]
pub struct Group {
    /// The heading in the object list.
    pub title: &'static str,
    /// What several of them are called in a sentence.
    pub many: &'static str,
    pub icon: &'static [Mark],
    /// A level has at least and at most so many.
    pub least: usize,
    pub most: usize,
    /// Why one of the `least` cannot be deleted.
    pub needed: &'static str,
}

/// A line of an icon, on a 24 x 24 grid with y downwards.
#[derive(Debug)]
pub enum Mark {
    Line(&'static [[f32; 2]]),
    Closed(&'static [[f32; 2]]),
    /// Centre and radius.
    Circle([f32; 2], f32),
}

/// The icon of a plain thing.
pub(crate) const CUBE_ICON: &[Mark] = &[
    Mark::Closed(&[
        [12.0, 3.0],
        [20.0, 7.5],
        [20.0, 16.5],
        [12.0, 21.0],
        [4.0, 16.5],
        [4.0, 7.5],
    ]),
    Mark::Line(&[[4.0, 7.5], [12.0, 12.0], [20.0, 7.5]]),
    Mark::Line(&[[12.0, 12.0], [12.0, 21.0]]),
];

/// Which way the editor turns an object.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turns {
    /// About the vertical only.
    Yaw,
    /// About the vertical and about its own side and forward axes.
    Free,
}

/// A kind of object.
#[derive(Clone, Copy, Debug)]
pub struct ObjectKind {
    /// Its name in level files, never changed once files have it. A module that others may
    /// use puts its own name and a dot before it.
    pub name: &'static str,
    /// Index into `Catalog::groups`.
    pub group: usize,
    pub turns: Turns,
    /// How a new one is put down.
    pub stands: Stands,
    /// Its properties, by the section of the inspector that shows them.
    pub sections: &'static [Section],
    /// What the user calls an object with these values; its number is added.
    pub called: fn(&Values) -> &'static str,
    /// Minimum and maximum corner of an object with these values, in its own frame.
    pub bounds: fn(&Values) -> [Vec3; 2],
}

impl ObjectKind {
    /// The properties of all sections, in the order they are written in files.
    pub fn properties(&self) -> impl Iterator<Item = &'static Property> + use<> {
        self.sections.iter().flat_map(|section| section.properties)
    }

    pub fn property(&self, name: &str) -> Option<&'static Property> {
        self.properties().find(|property| property.name == name)
    }
}

/// Two kinds are the same if they have the same name.
impl PartialEq for ObjectKind {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
    }
}

/// How a new object of a kind is put down on the ground, at the point the camera looks at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stands {
    /// Upright at the nearest spot where it overlaps nothing, looking where the camera
    /// looks.
    FreeSpot,
    /// At the point itself, unturned.
    AtPoint,
    /// At the point itself, its +x rising by so many degrees along the heading of what the
    /// camera follows, else away from the camera.
    Rising(f32),
}

impl Stands {
    /// The turn of a new object; `along` is the horizontal direction it looks or rises to.
    pub fn rotation(self, along: Vec3) -> Quat {
        match self {
            Self::FreeSpot => facing(along),
            Self::AtPoint => Quat::IDENTITY,
            Self::Rising(degrees) => facing(along) * Quat::from_rotation_z(degrees.to_radians()),
        }
    }
}

/// A section of the inspector.
#[derive(Debug)]
pub struct Section {
    pub title: &'static str,
    pub properties: &'static [Property],
}

/// Something about an object that the editor changes and a level file keeps.
#[derive(Debug)]
pub struct Property {
    /// Its name in level files and in the calls of `editor::EditScene`.
    pub name: &'static str,
    pub label: &'static str,
    pub hint: &'static str,
    pub kind: PropertyKind,
    /// Of a new object, and when a file leaves it out.
    pub default: Value,
}

#[derive(Debug)]
pub enum PropertyKind {
    /// One of several (`Value::Choice`).
    Choice(&'static [Choice]),
    /// `Value::Integer` from `least` to `most`; `drag` is the change per point the pointer
    /// is dragged.
    Integer { least: i32, most: i32, drag: f32 },
    /// `Value::Integers`, each from `least` to `most`.
    Integers {
        least: i32,
        most: i32,
        drag: f32,
        parts: [Part; 3],
    },
    /// `Value::Flag` that exactly one object of the kind has: giving it to one takes it from
    /// the other. A button, with these labels while another and while this one has it; the
    /// object list marks the one that has it with `tag`.
    OnlyOne {
        take: &'static str,
        taken: &'static str,
        tag: &'static str,
    },
}

/// An option of a `PropertyKind::Choice`.
#[derive(Debug)]
pub struct Choice {
    /// In level files.
    pub name: &'static str,
    /// On its button, which may be narrow.
    pub label: &'static str,
    pub hint: &'static str,
}

/// One number of a `PropertyKind::Integers`.
#[derive(Debug)]
pub struct Part {
    pub letter: &'static str,
    pub hint: &'static str,
}

/// The value of a property.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Value {
    Flag(bool),
    Integer(i32),
    Integers([i32; 3]),
    /// Index into the options.
    Choice(usize),
}

impl Property {
    /// The option of a choice that files call `name`.
    pub fn option(&self, name: &str) -> Option<Value> {
        let PropertyKind::Choice(options) = &self.kind else {
            return None;
        };
        let found = options.iter().position(|option| option.name == name);
        found.map(Value::Choice)
    }

    /// The option after `index`, the first after the last.
    pub fn next_option(&self, index: usize) -> Value {
        let count = match &self.kind {
            PropertyKind::Choice(options) => options.len(),
            _ => 0,
        };
        Value::Choice(if index + 1 < count { index + 1 } else { 0 })
    }

    /// `value` brought within the limits; the default if it is of another type.
    pub fn limited(&self, value: Value) -> Value {
        match (&self.kind, value) {
            (PropertyKind::Integer { least, most, .. }, Value::Integer(v)) => {
                Value::Integer(v.clamp(*least, *most))
            }
            (PropertyKind::Integers { least, most, .. }, Value::Integers(v)) => {
                Value::Integers(v.map(|v| v.clamp(*least, *most)))
            }
            (PropertyKind::Choice(options), Value::Choice(index)) if index < options.len() => value,
            (PropertyKind::OnlyOne { .. }, Value::Flag(_)) => value,
            _ => self.default,
        }
    }
}

/// The model file that an object shows.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelRef {
    /// Relative to the `assets` folder, with `/`.
    pub path: Arc<str>,
    /// Minimum and maximum corner of the model at the size of the file, as it was when the
    /// object was placed.
    pub bounds: [Vec3; 2],
    /// The clip that the level loops on the model from its beginning; a level file keeps it
    /// as the property `animation`.
    pub animation: Option<Arc<str>>,
}

/// The values of an object's properties, by name, and the model that it shows, if any.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Values(Vec<(&'static str, Value)>, Option<ModelRef>);

impl Values {
    pub fn new(values: Vec<(&'static str, Value)>) -> Self {
        Self(values, None)
    }

    /// These values with the model `model`.
    pub fn with_model(mut self, model: Option<ModelRef>) -> Self {
        self.1 = model;
        self
    }

    pub fn model(&self) -> Option<&ModelRef> {
        self.1.as_ref()
    }

    /// Changes the clip of the model; nothing without a model.
    pub(crate) fn set_animation(&mut self, clip: Option<Arc<str>>) {
        if let Some(model) = &mut self.1 {
            model.animation = clip;
        }
    }

    pub fn get(&self, name: &str) -> Option<Value> {
        let found = self.0.iter().find(|(known, _)| *known == name);
        found.map(|&(_, value)| value)
    }

    /// Changes the value called `name`, if there is one.
    pub fn set(&mut self, name: &str, value: Value) {
        if let Some((_, old)) = self.0.iter_mut().find(|(known, _)| *known == name) {
            *old = value;
        }
    }

    /// The chosen option of `name`, the first if there is no such choice.
    pub fn choice(&self, name: &str) -> usize {
        match self.get(name) {
            Some(Value::Choice(index)) => index,
            _ => 0,
        }
    }

    /// The flag `name`, `false` if there is none.
    pub fn flag(&self, name: &str) -> bool {
        self.get(name) == Some(Value::Flag(true))
    }

    /// The number `name`, 0 if there is none.
    pub fn integer(&self, name: &str) -> i32 {
        match self.get(name) {
            Some(Value::Integer(value)) => value,
            _ => 0,
        }
    }

    /// The numbers `name`, zeros if there are none.
    pub fn integers(&self, name: &str) -> [i32; 3] {
        match self.get(name) {
            Some(Value::Integers(value)) => value,
            _ => [0; 3],
        }
    }
}

/// An entry of the Add menu.
#[derive(Clone, Copy, Debug)]
pub struct Addition {
    pub label: &'static str,
    /// The name of the kind it adds one of.
    pub kind: &'static str,
    /// The values that differ from the defaults of the kind.
    pub values: &'static [(&'static str, Value)],
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_brought_within_the_limits_of_their_property() {
        let of = |kind, default| Property {
            name: "p",
            label: "",
            hint: "",
            kind,
            default,
        };
        let speed = of(
            PropertyKind::Integer {
                least: 0,
                most: 150,
                drag: 1.0,
            },
            Value::Integer(5),
        );
        assert_eq!(speed.limited(Value::Integer(900)), Value::Integer(150));
        assert_eq!(speed.limited(Value::Integer(-1)), Value::Integer(0));
        // Of another type: the default.
        assert_eq!(speed.limited(Value::Flag(true)), Value::Integer(5));
        let choice = of(
            PropertyKind::Choice(&[Choice {
                name: "a",
                label: "A",
                hint: "",
            }]),
            Value::Choice(0),
        );
        assert_eq!(choice.limited(Value::Choice(1)), Value::Choice(0));
    }

    #[test]
    fn values_are_found_by_name_and_missing_ones_are_nothing() {
        let values = Values::new(vec![
            ("type", Value::Choice(1)),
            ("spin", Value::Integers([1, 2, 3])),
        ]);
        assert_eq!((values.choice("type"), values.choice("x")), (1, 0));
        assert_eq!(values.integers("spin"), [1, 2, 3]);
        assert_eq!((values.integer("spin"), values.flag("type")), (0, false));
        assert_eq!(values.get("x"), None);
    }
}
