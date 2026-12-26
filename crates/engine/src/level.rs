//! Level files: the objects of a level by kind, its named zones and its sun, as JSON that
//! people can read. What a kind is called, which properties it has and how many there may be
//! comes from a module's `object::Catalog`; this file knows no kind of its own.
//!
//! The file format is its own set of types, not those of the running world, so that a change
//! there does not silently change what is written. Ids and physics handles are not in it:
//! everything gets new ids when it is loaded. The order of the objects is kept, because the
//! order in which bodies are added is part of a run.
//!
//! Version 3 is written:
//!
//! ```json
//! {
//!   "version": 3,
//!   "sun": null,
//!   "objects": [
//!     { "kind": "wall", "number": 1, "position": [-0.5, 1.5, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0] }
//!   ],
//!   "zones": [
//!     { "name": "finish", "shape": "box", "half_extents": [2.0, 1.0, 4.0],
//!       "position": [9.0, 1.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0] }
//!   ]
//! }
//! ```
//!
//! The light and sky around the sun (`environment`) are in an optional `"environment"`
//! section, written only if it differs from the default: `sun_colour`, `sun_strength`,
//! `zenith_colour`, `horizon_colour`, `ambient_colour`, `ambient_strength` and `fog` (`on`,
//! `colour`, `start`, `end`); colours are three numbers from 0 to 1 in linear light. A wrong
//! value there is a warning and has its default. Builds older than the section reject a file
//! that has it.
//!
//! An object or zone that the editor lists under another one has that one's name in
//! `"parent"` (`hierarchy`). It is left out where there is none, so a level without parents
//! is written as before. A parent that is not there, is the object itself or closes a circle
//! is dropped with a warning. Builds older than the field reject a file that has it.
//!
//! An object whose kind has properties has them in `"properties"`, by name; one that is left
//! out has the default of the kind. New optional fields of an object (its colour, say) need
//! no new version: a file without them reads as before, and a build that does not know them
//! rejects a file that has them rather than losing them. Older versions are read by the
//! module that wrote them (`Catalog::older`).
//!
//! Everything read is checked, and what is wrong is an error, never a panic: another
//! version, unknown or missing fields, numbers that are not finite or out of range, too many
//! or too few of a group, two objects of one name, positions outside the editor's limits,
//! rotations of zero length. A position at most `POSITION_TOLERANCE` outside the limits is
//! moved onto them (hand-rounded numbers). Objects of unknown kinds are no error: they are
//! kept as they are and written back (`UnknownObjects`), so that a level survives a program
//! that lacks one of its modules; whoever loads it reports them.
//!
//! Saving writes a temporary file next to the target and then renames it over the target, so
//! a failed save leaves an existing file as it was. Saved numbers are the shortest decimals
//! that read back to the same `f32`, so a saved level loads bit for bit.

use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use glam::{Quat, Vec3};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value as Json;

use crate::assets;
use crate::base::Pose;
use crate::hierarchy::{Link, Parents, zone_key};
use crate::log;
use crate::model_object;
use crate::object::{
    Catalog, Group, MAX_NUMBER, ModelRef, ObjectKind, Property, PropertyKind, Value, Values,
};
use crate::placement;
use crate::sun::{self, Sun};
use crate::world::ObjectIds;
use crate::zone::{self, MAX_NAME_CHARS, MAX_ZONES, Zone, ZoneShape, Zones};

mod environment;
#[cfg(feature = "editor")]
pub(crate) mod files;
pub(crate) mod message;

/// The version written into new files.
pub(crate) const FORMAT_VERSION: u32 = 3;
/// The directory of level files, next to `assets` (the repository root).
pub const DIR_NAME: &str = assets::SCENES_DIR_NAME;
/// The longest file name that `plain_name` accepts, without `.json`.
pub(crate) const MAX_NAME_LEN: usize = 64;
/// Larger files are not read.
pub const MAX_FILE_BYTES: u64 = 1 << 20;
/// At most this many characters of a string from a file are quoted in a message.
const QUOTED_CHARS: usize = 40;
/// A position this close (m) to the editor's limits is moved onto them; farther is an
/// error.
pub(crate) const POSITION_TOLERANCE: f32 = 1e-3;
/// A rotation whose squared length is this close to 1 is used as written, bit for bit;
/// others are normalized.
const UNIT_TOLERANCE: f64 = 1e-5;
/// A rotation shorter than this is an error.
const MIN_ROTATION_LENGTH: f64 = 1e-6;
/// At most this many unknown kinds are named in a message.
const KINDS_NAMED: usize = 5;

// ---------------------------------------------------------------------------------------
// The checked content of a level.

/// One object of a level.
#[derive(Clone, Debug, PartialEq)]
pub struct LevelObject {
    pub kind: &'static ObjectKind,
    /// Tells objects of one name apart ("wall 2"), 1 to `MAX_NUMBER`.
    pub number: u32,
    pub pose: Pose,
    pub values: Values,
}

impl LevelObject {
    /// What the user calls it, for example "wall 2".
    pub fn name(&self) -> String {
        format!("{} {}", (self.kind.called)(&self.values), self.number)
    }
}

/// The objects of a level whose kinds the program does not know, as their JSON, in the order
/// of the file. Nothing changes them; saving writes them after the other objects.
#[derive(Clone, Debug, Default)]
pub struct UnknownObjects(Arc<[Json]>);

impl PartialEq for UnknownObjects {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.0 == other.0
    }
}

impl UnknownObjects {
    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// What to tell the user about them: "2 objects of unknown kinds are kept but not shown:
    /// \"traffic.cone\"". `None` if there are none.
    pub fn warning(&self) -> Option<String> {
        let mut kinds: Vec<&str> = Vec::new();
        for kind in self
            .0
            .iter()
            .filter_map(|object| object.get("kind")?.as_str())
        {
            if !kinds.contains(&kind) {
                kinds.push(kind);
            }
        }
        let more = if kinds.len() > KINDS_NAMED {
            ", ..."
        } else {
            ""
        };
        let named: Vec<String> = kinds
            .iter()
            .take(KINDS_NAMED)
            .map(|kind| format!("\"{}\"", quoted(kind)))
            .collect();
        let count = match self.len() {
            0 => return None,
            1 => "1 object of an unknown kind is".to_string(),
            count => format!("{count} objects of unknown kinds are"),
        };
        Some(format!(
            "{count} kept in the level but not shown: {}{more}",
            named.join(", ")
        ))
    }
}

/// The parts of a level that no step touches, as a running world holds them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Passive {
    pub zones: Zones,
    pub parents: Parents,
    pub unknown: UnknownObjects,
}

impl Passive {
    pub fn new(zones: &[Zone], unknown: UnknownObjects, ids: &mut ObjectIds) -> Self {
        Self {
            zones: Zones::with_ids(zones, ids),
            parents: Parents::default(),
            unknown,
        }
    }
}

/// What a level file holds, checked: every value is within the editor's limits.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Level {
    pub objects: Vec<LevelObject>,
    pub unknown: UnknownObjects,
    pub zones: Vec<Zone>,
    /// Which of them belong under which; never in a circle.
    pub parents: Vec<Link>,
    pub sun: Sun,
}

impl Level {
    fn parent_of(&self, child: &str) -> Option<&str> {
        let link = self.parents.iter().find(|link| link.child == child);
        link.map(|link| link.parent.as_str())
    }
}

/// A level as read, before the checks. For the readers of older versions.
#[derive(Debug, Default)]
pub struct Draft {
    pub objects: Vec<DraftObject>,
    pub unknown: Vec<Json>,
    pub zones: Vec<Zone>,
    /// Azimuth and elevation in degrees; `None` for the default light.
    pub sun: Option<[f32; 2]>,
    /// The `"environment"` section as it is; it is checked value by value.
    pub environment: Option<Json>,
    /// The parents as named, not yet checked.
    pub parents: Vec<(Child, String)>,
}

/// What has a parent in a `Draft`: an index into its objects or its zones.
#[derive(Clone, Copy, Debug)]
pub enum Child {
    Object(usize),
    Zone(usize),
}

/// See `Draft`.
#[derive(Debug)]
pub struct DraftObject {
    pub kind: &'static ObjectKind,
    pub number: u32,
    pub position: [f32; 3],
    pub rotation: [f32; 4],
    /// May lack properties, which then have their defaults, and be out of range.
    pub values: Vec<(&'static str, Value)>,
    /// Of an object of the kind `model`, else `None`.
    pub model: Option<ModelRef>,
}

// ---------------------------------------------------------------------------------------
// The file format, version 3. A change that is more than a new optional field needs a new
// `FORMAT_VERSION`.

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileV3 {
    /// Read by `VersionProbe` before this.
    #[serde(rename = "version")]
    _version: u32,
    /// `null` (or left out) is the default light.
    #[serde(default)]
    sun: Option<SunV3>,
    #[serde(default)]
    environment: Option<Json>,
    /// Each is read once more when its kind is known.
    objects: Vec<Json>,
    #[serde(default)]
    zones: Vec<ZoneV3>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SunV3 {
    /// Degrees from +x towards +z, 0 to 360.
    azimuth_deg: f32,
    /// Degrees above the horizon, `sun::MIN_ELEVATION` to `sun::MAX_ELEVATION`.
    elevation_deg: f32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ObjectV3 {
    #[serde(rename = "kind")]
    _kind: String,
    number: u32,
    /// Metres; y is up, the ground is y = 0.
    position: [Exact; 3],
    /// Unit quaternion x, y, z, w.
    rotation: [Exact; 4],
    #[serde(default)]
    properties: serde_json::Map<String, Json>,
    #[serde(default)]
    model: Option<ModelV3>,
    #[serde(default)]
    parent: Option<String>,
}

/// The model of an object of the kind `model`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ModelV3 {
    /// Relative to `assets`, with `/`.
    path: String,
    /// The box of the model at the size of its file.
    min: [Exact; 3],
    max: [Exact; 3],
}

#[derive(Serialize)]
struct ModelOut<'a> {
    path: &'a str,
    min: [f32; 3],
    max: [f32; 3],
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ZoneV3 {
    /// Unique in the level.
    name: String,
    shape: ShapeV3,
    /// Of a box, in metres along its own axes.
    half_extents: [f32; 3],
    position: [f32; 3],
    rotation: [f32; 4],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    parent: Option<String>,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum ShapeV3 {
    Box,
}

/// Only the version, read first so that a newer file gets a clear message.
#[derive(Deserialize)]
struct VersionProbe {
    version: u64,
}

/// An `f32` read from a number that is already an `f64` (`Json`). Rounding the `f64` could
/// miss the `f32` nearest to what the file says; its shortest decimal is what the file says.
struct Exact(f32);

impl<'de> Deserialize<'de> for Exact {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wide = f64::deserialize(deserializer)?;
        let value: f32 = wide.to_string().parse().unwrap_or(f32::INFINITY);
        if value.is_finite() {
            Ok(Self(value))
        } else {
            Err(serde::de::Error::custom("number out of range"))
        }
    }
}

#[derive(Serialize)]
struct FileOut<'a> {
    version: u32,
    sun: Option<SunV3>,
    #[serde(skip_serializing_if = "Option::is_none")]
    environment: Option<environment::EnvironmentOut>,
    objects: Vec<AnyObjectOut<'a>>,
    zones: Vec<ZoneV3>,
}

#[derive(Serialize)]
#[serde(untagged)]
enum AnyObjectOut<'a> {
    Known(ObjectOut<'a>),
    Unknown(&'a Json),
}

#[derive(Serialize)]
struct ObjectOut<'a> {
    kind: &'static str,
    number: u32,
    position: [f32; 3],
    rotation: [f32; 4],
    #[serde(skip_serializing_if = "Option::is_none")]
    model: Option<ModelOut<'a>>,
    #[serde(skip_serializing_if = "PropertiesOut::is_empty")]
    properties: PropertiesOut<'a>,
    #[serde(skip_serializing_if = "Option::is_none")]
    parent: Option<&'a str>,
}

/// The properties of an object in the order of its kind. All are written, whatever their
/// defaults, so that a later change of a default changes no level; only `OnlyOne` is left
/// out where it is not set.
struct PropertiesOut<'a> {
    kind: &'static ObjectKind,
    values: &'a Values,
}

impl PropertiesOut<'_> {
    fn is_empty(&self) -> bool {
        self.kind.properties().next().is_none()
    }
}

impl Serialize for PropertiesOut<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        for property in self.kind.properties() {
            let value = self.values.get(property.name).unwrap_or(property.default);
            match (&property.kind, value) {
                (PropertyKind::OnlyOne { .. }, Value::Flag(false)) => {}
                (PropertyKind::Choice(options), Value::Choice(index)) => {
                    if let Some(option) = options.get(index) {
                        map.serialize_entry(property.name, option.name)?;
                    }
                }
                (_, Value::Flag(value)) => map.serialize_entry(property.name, &value)?,
                (_, Value::Integer(value)) => map.serialize_entry(property.name, &value)?,
                (_, Value::Integers(value)) => map.serialize_entry(property.name, &value)?,
                // A choice of something that has no options: nothing to write.
                (_, Value::Choice(_)) => {}
            }
        }
        // The one property that is text. A level without it is written as before it was.
        if let Some(clip) = self.values.model().and_then(|m| m.animation.as_deref()) {
            map.serialize_entry(model_object::ANIMATION, clip)?;
        }
        map.end()
    }
}

// ---------------------------------------------------------------------------------------
// Errors.

/// Why a level file could not be read, checked or written.
#[derive(Debug)]
pub enum LevelError {
    /// A file system step failed; `step` says which.
    Io {
        step: &'static str,
        source: io::Error,
    },
    TooLarge,
    /// Not JSON, or not the structure of the format (with line and column).
    Json(serde_json::Error),
    /// An object is not of the structure of the format; `place` counts from 1.
    Object {
        place: usize,
        detail: String,
    },
    UnsupportedVersion(u64),
    NotFinite {
        what: String,
    },
    ZeroRotation {
        what: String,
    },
    /// Too many or too few objects of a group.
    Count {
        group: &'static Group,
        count: usize,
    },
    /// Something is not one of what it can be.
    Unknown {
        what: String,
        detail: String,
    },
    OutOfRange {
        what: String,
        detail: String,
    },
    /// Two things have one name.
    Duplicate {
        what: String,
    },
    /// The name typed in the panel cannot be a file name.
    BadName(&'static str),
    /// There is no `assets` directory, so there is no place for the levels.
    NoLevelsDir,
}

impl fmt::Display for LevelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { step, source } => write!(f, "{step}: {source}"),
            Self::TooLarge => write!(f, "the file is larger than {MAX_FILE_BYTES} bytes"),
            Self::Json(error) => write!(f, "{error}"),
            Self::Object { place, detail } => write!(f, "object {place} of the list: {detail}"),
            Self::UnsupportedVersion(version) => write!(
                f,
                "unsupported version {version} (this build reads up to version {FORMAT_VERSION})"
            ),
            Self::NotFinite { what } => write!(f, "{what}: a number is not finite"),
            Self::ZeroRotation { what } => write!(f, "{what}: the rotation has zero length"),
            Self::Count { group, count } if group.least > 0 => write!(
                f,
                "{count} {}, from {} to {} are allowed",
                group.many, group.least, group.most
            ),
            Self::Count { group, count } => write!(
                f,
                "{count} {}, at most {} are allowed",
                group.many, group.most
            ),
            Self::Unknown { what, detail } | Self::OutOfRange { what, detail } => {
                write!(f, "{what}: {detail}")
            }
            Self::Duplicate { what } => write!(f, "there are two named {what}"),
            Self::BadName(reason) => write!(f, "{reason}"),
            Self::NoLevelsDir => write!(
                f,
                "no `{DIR_NAME}` directory: the `assets` directory was not found"
            ),
        }
    }
}

impl std::error::Error for LevelError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::Json(error) => Some(error),
            _ => None,
        }
    }
}

pub(crate) fn io_error(step: &'static str) -> impl FnOnce(io::Error) -> LevelError {
    move |source| LevelError::Io { step, source }
}

/// The start of a string from a file, short enough for a message.
pub fn quoted(text: &str) -> String {
    text.chars().take(QUOTED_CHARS).collect()
}

// ---------------------------------------------------------------------------------------
// Reading and writing text.

impl Level {
    /// The file text: pretty JSON with short number arrays on one line, and a final
    /// newline.
    pub fn to_json(&self) -> Result<String, LevelError> {
        let known = self.objects.iter().map(|object| {
            AnyObjectOut::Known(ObjectOut {
                kind: object.kind.name,
                number: object.number,
                position: object.pose.position.to_array(),
                rotation: object.pose.rotation.to_array(),
                model: object.values.model().map(|model| ModelOut {
                    path: &model.path,
                    min: model.bounds[0].to_array(),
                    max: model.bounds[1].to_array(),
                }),
                properties: PropertiesOut {
                    kind: object.kind,
                    values: &object.values,
                },
                parent: (!self.parents.is_empty())
                    .then(|| self.parent_of(&object.name()))
                    .flatten(),
            })
        });
        let unknown = self.unknown.0.iter().map(AnyObjectOut::Unknown);
        let file = FileOut {
            version: FORMAT_VERSION,
            sun: self
                .sun
                .custom_angles()
                .map(|(azimuth_deg, elevation_deg)| SunV3 {
                    azimuth_deg,
                    elevation_deg,
                }),
            environment: environment::written(&self.sun.environment),
            objects: known.chain(unknown).collect(),
            zones: self
                .zones
                .iter()
                .map(|zone| {
                    let ZoneShape::Box { half_extents } = zone.shape;
                    ZoneV3 {
                        name: zone.name.clone(),
                        shape: ShapeV3::Box,
                        half_extents: half_extents.to_array(),
                        position: zone.pose.position.to_array(),
                        rotation: zone.pose.rotation.to_array(),
                        parent: (!self.parents.is_empty())
                            .then(|| self.parent_of(&zone_key(&zone.name)))
                            .flatten()
                            .map(str::to_string),
                    }
                })
                .collect(),
        };
        let text = serde_json::to_string_pretty(&file).map_err(LevelError::Json)?;
        let mut text = compact_number_arrays(&text);
        text.push('\n');
        Ok(text)
    }

    /// Reads and checks file text of version 3, or of a version that `catalog.older` reads.
    pub fn from_json(text: &str, catalog: &Catalog) -> Result<Self, LevelError> {
        // Editors on Windows may start a UTF-8 file with a byte order mark.
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let probe: VersionProbe = serde_json::from_str(text).map_err(LevelError::Json)?;
        let draft = if probe.version == u64::from(FORMAT_VERSION) {
            read_v3(text, catalog)?
        } else {
            let older = catalog.older.and_then(|read| read(probe.version, text));
            let mut draft = older.ok_or(LevelError::UnsupportedVersion(probe.version))??;
            // The reader is a module's and knows its own catalog, whose groups are not
            // those of a joined one.
            for object in &mut draft.objects {
                let name = object.kind.name;
                object.kind = catalog.kind(name).ok_or_else(|| LevelError::Unknown {
                    what: name.to_string(),
                    detail: "there is no such kind".to_string(),
                })?;
            }
            draft
        };
        checked(draft, catalog)
    }
}

fn read_v3(text: &str, catalog: &Catalog) -> Result<Draft, LevelError> {
    let file: FileV3 = serde_json::from_str(text).map_err(LevelError::Json)?;
    let mut draft = Draft {
        sun: file.sun.map(|sun| [sun.azimuth_deg, sun.elevation_deg]),
        environment: file.environment,
        ..Draft::default()
    };
    for (index, mut zone) in file.zones.into_iter().enumerate() {
        if let Some(parent) = zone.parent.take() {
            draft.parents.push((Child::Zone(index), parent));
        }
        draft.zones.push(read_zone(zone));
    }
    for (index, object) in file.objects.into_iter().enumerate() {
        let place = index + 1;
        let Some(kind) = object.get("kind").and_then(Json::as_str) else {
            return Err(LevelError::Object {
                place,
                detail: "it has no \"kind\"".to_string(),
            });
        };
        match catalog.kind(kind) {
            Some(kind) => {
                let mut object =
                    ObjectV3::deserialize(object).map_err(|error| LevelError::Object {
                        place,
                        detail: format!("{} {error}", kind.name),
                    })?;
                if let Some(parent) = object.parent.take() {
                    let child = Child::Object(draft.objects.len());
                    draft.parents.push((child, parent));
                }
                draft.objects.push(read_object(kind, object)?);
            }
            None => draft.unknown.push(object),
        }
    }
    Ok(draft)
}

fn read_zone(zone: ZoneV3) -> Zone {
    let shape = match zone.shape {
        ShapeV3::Box => ZoneShape::Box {
            half_extents: Vec3::from_array(zone.half_extents),
        },
    };
    Zone {
        name: zone.name,
        pose: Pose {
            position: Vec3::from_array(zone.position),
            rotation: Quat::from_array(zone.rotation),
        },
        shape,
    }
}

fn read_object(kind: &'static ObjectKind, object: ObjectV3) -> Result<DraftObject, LevelError> {
    let what = || format!("{} {}", kind.name, object.number);
    let mut values = Vec::with_capacity(object.properties.len());
    let mut animation = None;
    for (name, json) in &object.properties {
        if name == model_object::ANIMATION && kind.name == model_object::KIND_NAME {
            let clip = json.as_str().ok_or_else(|| LevelError::Unknown {
                what: what(),
                detail: format!("{name} is the name of a clip"),
            })?;
            animation = Some(Arc::from(clip));
            continue;
        }
        let Some(property) = kind.property(name) else {
            return Err(LevelError::Unknown {
                what: what(),
                detail: format!("there is no property \"{}\"", quoted(name)),
            });
        };
        let value = read_value(property, json).ok_or_else(|| LevelError::Unknown {
            what: what(),
            detail: not_a_value(property, json),
        })?;
        values.push((property.name, value));
    }
    Ok(DraftObject {
        kind,
        number: object.number,
        position: object.position.map(|value| value.0),
        rotation: object.rotation.map(|value| value.0),
        values,
        model: object.model.map(|model| ModelRef {
            path: model.path.into(),
            bounds: [model.min, model.max]
                .map(|corner| Vec3::from_array(corner.map(|value| value.0))),
            animation,
        }),
    })
}

/// The value of `property` that `json` says; `None` if it cannot be one.
fn read_value(property: &Property, json: &Json) -> Option<Value> {
    let integer = |json: &Json| i32::try_from(json.as_i64()?).ok();
    match &property.kind {
        PropertyKind::Choice(_) => property.option(json.as_str()?),
        PropertyKind::Integer { .. } => integer(json).map(Value::Integer),
        PropertyKind::Integers { .. } => match json.as_array()?.as_slice() {
            [a, b, c] => Some(Value::Integers([integer(a)?, integer(b)?, integer(c)?])),
            _ => None,
        },
        PropertyKind::OnlyOne { .. } => json.as_bool().map(Value::Flag),
    }
}

/// Why `json` is no value of `property`.
fn not_a_value(property: &Property, json: &Json) -> String {
    let wanted = match &property.kind {
        PropertyKind::Choice(options) => {
            let names: Vec<&str> = options.iter().map(|option| option.name).collect();
            format!("one of {}", names.join(", "))
        }
        PropertyKind::Integer { .. } => "a whole number".to_string(),
        PropertyKind::Integers { .. } => "three whole numbers".to_string(),
        PropertyKind::OnlyOne { .. } => "true or false".to_string(),
    };
    format!(
        "{} {} is not {wanted}",
        property.name,
        quoted(&json.to_string())
    )
}

/// Puts each array of plain numbers of pretty-printed JSON on one line:
/// `[\n  1.0,\n  2.0\n]` becomes `[1.0, 2.0]`. Other arrays and all strings stay as they are.
fn compact_number_arrays(pretty: &str) -> String {
    let mut out = String::with_capacity(pretty.len());
    let mut rest = pretty;
    while let Some(at) = rest.find(['[', '"']) {
        let (before, from) = rest.split_at(at);
        out.push_str(before);
        let taken = if from.starts_with('"') {
            string_length(from)
        } else if let Some(inside) = numbers_inside(from) {
            out.push('[');
            let mut first = true;
            for value in inside.split(',').map(str::trim).filter(|v| !v.is_empty()) {
                if !first {
                    out.push_str(", ");
                }
                out.push_str(value);
                first = false;
            }
            out.push(']');
            rest = &from[inside.len() + 2..];
            continue;
        } else {
            1
        };
        out.push_str(&from[..taken]);
        rest = &from[taken..];
    }
    out.push_str(rest);
    out
}

/// The length in bytes of the JSON string that `text` starts with, quotes included.
fn string_length(text: &str) -> usize {
    let mut escaped = false;
    for (index, byte) in text.bytes().enumerate().skip(1) {
        match byte {
            _ if escaped => escaped = false,
            b'\\' => escaped = true,
            b'"' => return index + 1,
            _ => {}
        }
    }
    text.len()
}

/// What is between the brackets of the array that `text` starts with, if that is numbers.
fn numbers_inside(text: &str) -> Option<&str> {
    let after = &text[1..];
    let inside = &after[..after.find(']')?];
    let plain = |c: char| c.is_ascii_digit() || " \t\r\n,.-+eE".contains(c);
    inside.chars().all(plain).then_some(inside)
}

// ---------------------------------------------------------------------------------------
// Checks.

fn checked(draft: Draft, catalog: &Catalog) -> Result<Level, LevelError> {
    for (index, group) in catalog.groups.iter().enumerate() {
        let of_group = draft.objects.iter().filter(|o| o.kind.group == index);
        let count = of_group.count();
        if !(group.least..=group.most).contains(&count) {
            return Err(LevelError::Count { group, count });
        }
    }
    let mut objects: Vec<LevelObject> = Vec::with_capacity(draft.objects.len());
    for object in draft.objects {
        let kind = object.kind;
        let values = Values::new(
            kind.properties()
                .map(|property| {
                    let given = object
                        .values
                        .iter()
                        .find(|(name, _)| *name == property.name);
                    (property.name, given.map_or(property.default, |g| g.1))
                })
                .collect(),
        )
        .with_model(object.model);
        let called = (kind.called)(&values);
        let what = format!("{called} {}", object.number);
        let wrong = match values.model() {
            Some(model) if kind.name == model_object::KIND_NAME => model_object::check(model).err(),
            Some(_) => Some("only a model has a model file".to_string()),
            None if kind.name == model_object::KIND_NAME => Some("it has no model".to_string()),
            None => None,
        };
        if let Some(detail) = wrong {
            return Err(LevelError::OutOfRange { what, detail });
        }
        if !(1..=MAX_NUMBER).contains(&object.number) {
            return Err(LevelError::OutOfRange {
                what,
                detail: format!("the number must be from 1 to {MAX_NUMBER}"),
            });
        }
        let same = |other: &LevelObject| {
            other.number == object.number
                && other.kind == kind
                && (kind.called)(&other.values) == called
        };
        if objects.iter().any(same) {
            return Err(LevelError::Duplicate { what });
        }
        for property in kind.properties() {
            check_range(&what, property, &values)?;
        }
        let bounds = (kind.bounds)(&values);
        let pose = checked_pose(&what, object.position, object.rotation, bounds)?;
        objects.push(LevelObject {
            kind,
            number: object.number,
            pose,
            values,
        });
    }
    for kind in catalog.kinds {
        check_only_one(kind, &objects)?;
    }
    let zones = checked_zones(draft.zones)?;
    let parents = checked_parents(draft.parents, &objects, &zones);
    Ok(Level {
        objects,
        unknown: UnknownObjects(draft.unknown.into()),
        zones,
        parents,
        sun: {
            let mut sun = checked_sun(draft.sun)?;
            sun.environment = environment::read(draft.environment.as_ref());
            sun
        },
    })
}

/// The links whose parent is there and closes no circle, objects first; the rest are
/// dropped with a warning.
fn checked_parents(
    mut named: Vec<(Child, String)>,
    objects: &[LevelObject],
    zones: &[Zone],
) -> Vec<Link> {
    if named.is_empty() {
        return Vec::new();
    }
    named.sort_by_key(|&(child, _)| match child {
        Child::Object(index) => (0, index),
        Child::Zone(index) => (1, index),
    });
    let names: Vec<String> = objects
        .iter()
        .map(LevelObject::name)
        .chain(zones.iter().map(|zone| zone_key(&zone.name)))
        .collect();
    let mut links: Vec<Link> = Vec::with_capacity(named.len());
    for (child, parent) in named {
        let child = match child {
            Child::Object(index) => objects.get(index).map(LevelObject::name),
            Child::Zone(index) => zones.get(index).map(|zone| zone_key(&zone.name)),
        };
        let Some(child) = child else {
            continue;
        };
        // Whether the chain above the parent comes back to the child.
        let mut above = Some(parent.as_str());
        while let Some(at) = above.filter(|&at| at != child) {
            let link = links.iter().find(|link| link.child == at);
            above = link.map(|link| link.parent.as_str());
        }
        let wrong = if !names.contains(&parent) {
            Some("there is no such thing")
        } else if above.is_some() {
            Some("it closes a circle")
        } else {
            None
        };
        match wrong {
            Some(why) => log::warning(
                "level",
                format_args!("{child}: parent \"{}\" dropped: {why}", quoted(&parent)),
            ),
            None => links.push(Link { child, parent }),
        }
    }
    links
}

fn check_range(what: &str, property: &Property, values: &Values) -> Result<(), LevelError> {
    let value = values.get(property.name).unwrap_or(property.default);
    if property.limited(value) == value {
        return Ok(());
    }
    let detail = match (&property.kind, value) {
        (PropertyKind::Integer { least, most, .. }, Value::Integer(value)) => {
            format!("{} {value} is not from {least} to {most}", property.name)
        }
        (PropertyKind::Integers { least, most, .. }, _) => {
            format!("each {} must be from {least} to {most}", property.name)
        }
        _ => format!("{} is of another type", property.name),
    };
    Err(LevelError::OutOfRange {
        what: what.to_string(),
        detail,
    })
}

/// That exactly one object of `kind`, if there are any, has each of its `OnlyOne`s.
fn check_only_one(kind: &ObjectKind, objects: &[LevelObject]) -> Result<(), LevelError> {
    let only_ones = kind
        .properties()
        .filter(|property| matches!(property.kind, PropertyKind::OnlyOne { .. }));
    for property in only_ones {
        let of_kind = objects.iter().filter(|object| object.kind == kind);
        let mut having = of_kind.clone().filter(|o| o.values.flag(property.name));
        let detail = match (having.next(), having.next()) {
            (Some(first), Some(second)) => {
                format!("both {} and {} have it", first.name(), second.name())
            }
            (None, _) if of_kind.count() > 0 => format!("no {} has it", kind.name),
            _ => continue,
        };
        return Err(LevelError::OutOfRange {
            what: property.name.to_string(),
            detail,
        });
    }
    Ok(())
}

/// The zones, whose poses are as the file says until here.
fn checked_zones(mut zones: Vec<Zone>) -> Result<Vec<Zone>, LevelError> {
    if zones.len() > MAX_ZONES {
        return Err(LevelError::Count {
            group: &zone::GROUP,
            count: zones.len(),
        });
    }
    for index in 0..zones.len() {
        let (before, rest) = zones.split_at_mut(index);
        let zone = &mut rest[0];
        let what = format!("zone \"{}\"", quoted(&zone.name));
        if !zone::valid_name(&zone.name) {
            return Err(LevelError::OutOfRange {
                what,
                detail: format!("the name must be a line of 1 to {MAX_NAME_CHARS} characters"),
            });
        }
        if before.iter().any(|other| other.name == zone.name) {
            return Err(LevelError::Duplicate { what });
        }
        let ZoneShape::Box { half_extents } = zone.shape;
        let sizes = half_extents.to_array();
        if !sizes.iter().all(|size| zone::HALF_EXTENTS.contains(size)) {
            return Err(LevelError::OutOfRange {
                what,
                detail: format!(
                    "each of half_extents must be from {} to {} m",
                    zone::HALF_EXTENTS.start(),
                    zone::HALF_EXTENTS.end()
                ),
            });
        }
        let Pose { position, rotation } = zone.pose;
        let bounds = zone.bounds();
        zone.pose = checked_pose(&what, position.to_array(), rotation.to_array(), bounds)?;
    }
    Ok(zones)
}

fn checked_sun(angles: Option<[f32; 2]>) -> Result<Sun, LevelError> {
    let mut sun = Sun::default();
    if let Some([azimuth, elevation]) = angles {
        if !azimuth.is_finite() || !elevation.is_finite() {
            return Err(LevelError::NotFinite {
                what: "sun".to_string(),
            });
        }
        if !(0.0..=360.0).contains(&azimuth)
            || !(sun::MIN_ELEVATION..=sun::MAX_ELEVATION).contains(&elevation)
        {
            return Err(LevelError::OutOfRange {
                what: "sun".to_string(),
                detail: format!(
                    "azimuth must be from 0 to 360 degrees and elevation from {} to {}",
                    sun::MIN_ELEVATION,
                    sun::MAX_ELEVATION
                ),
            });
        }
        sun.set_angles(azimuth, elevation);
    }
    Ok(sun)
}

/// Checks a pose against the editor's limits for an object of `bounds`.
fn checked_pose(
    what: &str,
    position: [f32; 3],
    rotation: [f32; 4],
    bounds: [Vec3; 2],
) -> Result<Pose, LevelError> {
    if !position.iter().chain(&rotation).all(|v| v.is_finite()) {
        return Err(LevelError::NotFinite {
            what: what.to_string(),
        });
    }
    // In f64, so that very large or very small finite values cannot overflow.
    let wide = rotation.map(f64::from);
    let length_squared: f64 = wide.iter().map(|v| v * v).sum();
    let length = length_squared.sqrt();
    if length < MIN_ROTATION_LENGTH {
        return Err(LevelError::ZeroRotation {
            what: what.to_string(),
        });
    }
    let rotation = if (length_squared - 1.0).abs() <= UNIT_TOLERANCE {
        Quat::from_array(rotation)
    } else {
        Quat::from_array(wide.map(|v| (v / length) as f32))
    };
    let pose = Pose {
        position: Vec3::from_array(position),
        rotation,
    };
    let limited = placement::clamped(pose, bounds);
    if limited.position.distance(pose.position) > POSITION_TOLERANCE {
        let floor = placement::floor_height(rotation, bounds);
        let [x, y, z] = position;
        return Err(LevelError::OutOfRange {
            what: what.to_string(),
            detail: format!(
                "position ({x}, {y}, {z}) is outside the editor's limits: x and z from \
                 -{area} to {area} m, y from {floor:.3} to {top} m with this rotation",
                area = placement::AREA,
                top = placement::MAX_HEIGHT,
            ),
        });
    }
    Ok(limited)
}

// ---------------------------------------------------------------------------------------
// Files.

/// Reads and checks a level file.
pub fn load_file(path: &Path, catalog: &Catalog) -> Result<Level, LevelError> {
    let file = File::open(path).map_err(io_error("cannot open the file"))?;
    let mut text = String::new();
    file.take(MAX_FILE_BYTES + 1)
        .read_to_string(&mut text)
        .map_err(io_error("cannot read the file"))?;
    if text.len() as u64 > MAX_FILE_BYTES {
        return Err(LevelError::TooLarge);
    }
    Level::from_json(&text, catalog)
}

/// Writes a level file. The text is checked to load again first; it is written to a
/// temporary file beside `path`, which then replaces `path`. On failure `path` is
/// unchanged and the temporary file is removed.
pub fn save_file(path: &Path, level: &Level, catalog: &Catalog) -> Result<(), LevelError> {
    let text = level.to_json()?;
    if text.len() as u64 > MAX_FILE_BYTES {
        return Err(LevelError::TooLarge);
    }
    Level::from_json(&text, catalog)?;
    let mut temporary_name = path
        .file_name()
        .ok_or(LevelError::BadName("the path has no file name"))?
        .to_os_string();
    temporary_name.push(".tmp");
    let temporary = path.with_file_name(temporary_name);
    let written = write_synced(&temporary, text.as_bytes())
        .and_then(|()| fs::rename(&temporary, path).map_err(io_error("cannot replace the file")));
    if written.is_err() {
        // Best effort: the temporary file may not even exist.
        let _ = fs::remove_file(&temporary);
    }
    written
}

fn write_synced(path: &Path, bytes: &[u8]) -> Result<(), LevelError> {
    let step = "cannot write the temporary file";
    let mut file = File::create(path).map_err(io_error(step))?;
    file.write_all(bytes).map_err(io_error(step))?;
    file.sync_all().map_err(io_error(step))
}

/// The plain level name of what was typed: surrounding spaces and one `.json` at the end
/// are dropped. Only ASCII letters, digits, `-` and `_` are allowed (so no path
/// separators, dots or drive letters), at most `MAX_NAME_LEN` of them, and not a name that
/// Windows reserves for a device.
pub(crate) fn plain_name(typed: &str) -> Result<&str, LevelError> {
    let trimmed = typed.trim();
    let name = trimmed.strip_suffix(".json").unwrap_or(trimmed);
    if name.is_empty() {
        return Err(LevelError::BadName("type a file name first"));
    }
    if name.len() > MAX_NAME_LEN {
        return Err(LevelError::BadName("the name is too long"));
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(LevelError::BadName(
            "use only letters, digits, - and _ in the name",
        ));
    }
    let upper = name.to_ascii_uppercase();
    let device = matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (upper.len() == 4
            && (upper.starts_with("COM") || upper.starts_with("LPT"))
            && upper.ends_with(|c: char| c.is_ascii_digit()));
    if device {
        return Err(LevelError::BadName("Windows reserves this name"));
    }
    Ok(name)
}

/// The names of the levels in `dir` that can be loaded by name, sorted without regard to
/// case. The files are not read: a broken one is listed and fails when it is loaded. A
/// directory that does not exist holds none.
pub fn list_levels(dir: &Path) -> Result<Vec<String>, LevelError> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(io_error("cannot read the scenes directory")(error)),
    };
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == "json") && path.is_file())
        .filter_map(|path| {
            let stem = path.file_stem()?.to_str()?;
            // Only a name that leads back to this file.
            (plain_name(stem).ok()? == stem).then(|| stem.to_string())
        })
        .collect();
    names.sort_by_cached_key(|name| (name.to_ascii_lowercase(), name.clone()));
    Ok(names)
}

/// The path of the level called `name` (see `plain_name`) in `dir`.
pub(crate) fn path_in(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}.json"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::{Choice, Section, Stands, Turns};

    const CUBE: [Vec3; 2] = [Vec3::splat(-0.5), Vec3::splat(0.5)];

    /// A module with a lamp that has one property of each kind, and a crate that has none.
    static CATALOG: Catalog = Catalog {
        groups: &[Group {
            title: "THINGS",
            many: "things",
            icon: &[],
            least: 0,
            most: 6,
            needed: "",
        }],
        kinds: &[
            ObjectKind {
                name: "light.lamp",
                group: 0,
                turns: Turns::Free,
                stands: Stands::AtPoint,
                sections: &[Section {
                    title: "Light",
                    properties: &[
                        property("bulb", BULB, Value::Choice(1)),
                        property("watts", NUMBER, Value::Integer(40)),
                        property("tilt", NUMBERS, Value::Integers([1, 2, 3])),
                        property("main", MAIN, Value::Flag(false)),
                    ],
                }],
                called: |values| ["old lamp", "lamp"][values.choice("bulb")],
                bounds: |_| CUBE,
            },
            ObjectKind {
                name: "crate",
                group: 0,
                turns: Turns::Yaw,
                stands: Stands::AtPoint,
                sections: &[],
                called: |_| "crate",
                bounds: |_| CUBE,
            },
        ],
        additions: &[],
        older: None,
        objects: "",
        keys: "",
    };
    const BULB: PropertyKind = PropertyKind::Choice(&[
        Choice {
            name: "wire",
            label: "",
            hint: "",
        },
        Choice {
            name: "led",
            label: "",
            hint: "",
        },
    ]);
    const NUMBER: PropertyKind = PropertyKind::Integer {
        least: 1,
        most: 100,
        drag: 1.0,
    };
    const NUMBERS: PropertyKind = PropertyKind::Integers {
        least: -9,
        most: 9,
        drag: 1.0,
        parts: [const {
            crate::object::Part {
                letter: "",
                hint: "",
            }
        }; 3],
    };
    const MAIN: PropertyKind = PropertyKind::OnlyOne {
        take: "",
        taken: "",
        tag: "",
    };

    const fn property(name: &'static str, kind: PropertyKind, default: Value) -> Property {
        Property {
            name,
            label: "",
            hint: "",
            kind,
            default,
        }
    }

    fn read(text: &str) -> Result<Level, LevelError> {
        Level::from_json(text, &CATALOG)
    }

    fn error_of(text: &str) -> String {
        match read(text) {
            Ok(level) => panic!("accepted: {level:?}"),
            Err(error) => error.to_string(),
        }
    }

    const PLACE: &str = r#""position": [1.0, 0.5, 2.0], "rotation": [0.0, 0.0, 0.0, 1.0]"#;

    /// A level file with these objects and zones.
    fn file(objects: &str, zones: &str) -> String {
        format!(r#"{{"version": 3, "objects": [{objects}], "zones": [{zones}]}}"#)
    }

    fn lamp(number: u32, properties: &str) -> String {
        format!(
            r#"{{"kind": "light.lamp", "number": {number}, {PLACE}, "properties": {{{properties}}}}}"#
        )
    }

    fn zone(name: &str, half_extents: &str) -> String {
        format!(
            r#"{{"name": "{name}", "shape": "box", "half_extents": {half_extents},
                 "position": [0.0, 1.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0]}}"#
        )
    }

    #[test]
    fn floats_round_trip_exactly() {
        // xorshift64* over bit patterns; every finite f32 must come back unchanged.
        let mut state: u64 = 12345;
        for _ in 0..200_000 {
            state ^= state >> 12;
            state ^= state << 25;
            state ^= state >> 27;
            let value = f32::from_bits((state.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 32) as u32);
            if !value.is_finite() {
                continue;
            }
            let text = serde_json::to_string(&value).expect("serializes");
            let back: f32 = serde_json::from_str(&text).expect("parses");
            assert_eq!(back.to_bits(), value.to_bits(), "{text}");
            // The numbers of an object go through `Json`.
            let json: Json = serde_json::from_str(&text).expect("parses");
            let exact = Exact::deserialize(json).expect("a number");
            assert_eq!(exact.0.to_bits(), value.to_bits(), "{text}");
        }
    }

    #[test]
    fn names_are_plain() {
        assert_eq!(plain_name(" crash_1 ").ok(), Some("crash_1"));
        assert_eq!(plain_name("crash-1.json").ok(), Some("crash-1"));
        for bad in [
            "", "  ", "a/b", "a\\b", "..", "../x", "c:x", "a.b", "con", "Nul", "COM1", "lpt9",
            "x y", "élan", ".json",
        ] {
            assert!(plain_name(bad).is_err(), "{bad:?}");
        }
        assert!(plain_name(&"a".repeat(MAX_NAME_LEN)).is_ok());
        assert!(plain_name(&"a".repeat(MAX_NAME_LEN + 1)).is_err());
        assert!(plain_name("console").is_ok());
    }

    #[test]
    fn properties_are_read_by_the_description_of_the_kind() {
        let given = r#""watts": 7, "bulb": "wire", "main": true, "tilt": [0, -9, 9]"#;
        let level = read(&file(&format!("{}, {}", lamp(1, given), lamp(1, "")), ""));
        let level = level.expect("an old lamp 1 and a lamp 1 are two");
        let [first, second] = level.objects.as_slice() else {
            panic!("two objects");
        };
        assert_eq!(first.name(), "old lamp 1");
        assert_eq!(first.values.integer("watts"), 7);
        assert_eq!(first.values.integers("tilt"), [0, -9, 9]);
        assert!(first.values.flag("main") && !second.values.flag("main"));
        // Left out: the defaults of the kind.
        assert_eq!(second.name(), "lamp 1");
        assert_eq!(second.values.integer("watts"), 40);
        let text = level.to_json().expect("writes");
        assert_eq!(read(&text).expect("reads"), level);
        // All values are written but the one that only one has.
        assert_eq!(text.matches("\"watts\"").count(), 2);
        assert_eq!(text.matches("\"main\"").count(), 1);
    }

    #[test]
    fn a_value_that_a_property_cannot_have_is_an_error() {
        for (properties, says) in [
            (r#""watts": 101"#, "lamp 1: watts 101 is not from 1 to 100"),
            (r#""watts": 1.5"#, "watts 1.5 is not a whole number"),
            (r#""watts": 5000000000"#, "is not a whole number"),
            (r#""watts": null"#, "watts null"),
            (r#""bulb": "gas""#, "bulb \"gas\" is not one of wire, led"),
            (r#""bulb": 1"#, "is not one of"),
            (r#""tilt": [0, 0]"#, "three whole numbers"),
            (r#""tilt": [0, 0, 10]"#, "each tilt must be from -9 to 9"),
            (r#""main": 1"#, "true or false"),
            (r#""colour": "red""#, "there is no property \"colour\""),
        ] {
            let error = error_of(&file(&lamp(1, properties), ""));
            assert!(error.contains(says), "{properties}: {error}");
        }
        let error = error_of(&file(&lamp(1, ""), ""));
        assert_eq!(error, "main: no light.lamp has it");
    }

    #[test]
    fn broken_objects_name_their_place_in_the_list() {
        let good = format!(r#"{{"kind": "crate", "number": 1, {PLACE}}}"#);
        for (object, says) in [
            ("3".to_string(), "object 2 of the list: it has no \"kind\""),
            (r#"{"kind": 7}"#.to_string(), "it has no \"kind\""),
            (
                r#"{"kind": "crate"}"#.to_string(),
                "crate missing field `number`",
            ),
            (
                format!(r#"{{"kind": "crate", "number": 2, "colour": [1, 0, 0], {PLACE}}}"#),
                "unknown field `colour`",
            ),
            (
                r#"{"kind": "crate", "number": 2, "position": [1e39, 0, 0], "rotation": [0, 0, 0, 1]}"#
                    .to_string(),
                "number out of range",
            ),
            (good.clone(), "there are two named crate 1"),
        ] {
            let error = error_of(&file(&format!("{good}, {object}"), ""));
            assert!(error.contains(says), "{object}: {error}");
        }
        let many: Vec<String> = (1..=7)
            .map(|n| good.replace("1,", &format!("{n},")))
            .collect();
        assert_eq!(
            error_of(&file(&many.join(","), "")),
            "7 things, at most 6 are allowed"
        );
        for (text, says) in [
            ("", "EOF"),
            ("[]", "invalid length"),
            ("{}", "missing field `version`"),
            (r#"{"version": 3}"#, "missing field `objects`"),
            (r#"{"version": 2, "objects": []}"#, "unsupported version 2"),
            (r#"{"version": 4, "future": 1}"#, "unsupported version 4"),
            (r#"{"version": -3}"#, "invalid value"),
            (
                r#"{"version": 3, "objects": [], "roads": []}"#,
                "unknown field",
            ),
        ] {
            let error = error_of(text);
            assert!(error.contains(says), "{text}: {error}");
        }
    }

    #[test]
    fn unknown_kinds_are_kept_and_reported() {
        let cone = r#"{"kind": "traffic.cone", "size": [1, 2.5], "note": "[1,\n 2] \"x\" ["}"#;
        let robot =
            r#"{"kind": "robots.robot", "position": "anywhere", "deep": {"a": [null, 0.1]}}"#;
        let text = file(
            &format!("{cone}, {}, {robot}, {cone}", lamp(1, r#""main": true"#)),
            "",
        );
        let level = read(&text).expect("loads");
        assert_eq!((level.objects.len(), level.unknown.len()), (1, 3));
        assert_eq!(
            level.unknown.warning().expect("a warning"),
            "3 objects of unknown kinds are kept in the level but not shown: \
             \"traffic.cone\", \"robots.robot\""
        );
        let saved = level.to_json().expect("writes");
        assert_eq!(read(&saved).expect("loads"), level);
        // To the last value, in their order.
        let kept = |text: &str| -> Vec<Json> {
            let json: Json = serde_json::from_str(text).expect("JSON");
            let objects = json["objects"].as_array().expect("a list").clone();
            let unknown = objects.into_iter().filter(|o| o["kind"] != "light.lamp");
            unknown.collect()
        };
        assert_eq!(kept(&saved), kept(&text));
        assert!(Level::default().unknown.warning().is_none());
    }

    #[test]
    fn zones_are_read_checked_and_written() {
        let zones = [
            zone("finish [2]", "[2, 1, 0.5]"),
            zone("ramp \\u00e9", "[1, 1, 1]"),
        ];
        let level = read(&file("", &zones.join(","))).expect("loads");
        assert_eq!(level.zones.len(), 2);
        assert_eq!(level.zones[0].name, "finish [2]");
        assert!(level.zones[0].contains(Vec3::new(-1.9, 1.9, 0.4)));
        let text = level.to_json().expect("writes");
        assert!(text.contains("\"half_extents\": [2.0, 1.0, 0.5]"), "{text}");
        assert!(text.contains("\"name\": \"finish [2]\""), "{text}");
        assert_eq!(read(&text).expect("reads"), level);
        let good = zone("a", "[1, 1, 1]");
        for (zone, says) in [
            (good.clone(), "there are two named zone \"a\""),
            (zone("", "[1, 1, 1]"), "the name must be"),
            (zone(&"x".repeat(65), "[1, 1, 1]"), "the name must be"),
            (zone("a\\n", "[1, 1, 1]"), "the name must be"),
            (zone("b", "[1, 0, 1]"), "half_extents"),
            (zone("b", "[1, -1, 1]"), "half_extents"),
            (zone("b", "[1, 1, 101]"), "half_extents"),
            // It would reach into the ground.
            (zone("b", "[1, 1.5, 1]"), "outside the editor's limits"),
            (good.replace("box", "sphere"), "unknown variant `sphere`"),
            (
                good.replace("box", "box\", \"speed\": \"1"),
                "unknown field",
            ),
        ] {
            let error = error_of(&file("", &format!("{good}, {zone}")));
            assert!(error.contains(says), "{zone}: {error}");
        }
        let many: Vec<String> = (0..65).map(|n| zone(&n.to_string(), "[1, 1, 1]")).collect();
        assert_eq!(
            error_of(&file("", &many.join(","))),
            "65 zones, at most 64 are allowed"
        );
        // A level without the list has none.
        let none = read(r#"{"version": 3, "objects": []}"#).expect("loads");
        assert_eq!(none, Level::default());
    }

    #[test]
    fn poses_that_are_no_numbers_or_have_no_direction_are_errors() {
        // Non-finite values cannot be written in JSON; they are caught anyway.
        let bounds = CUBE;
        let nan = checked_pose("lamp", [f32::NAN, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0], bounds);
        assert!(matches!(nan, Err(LevelError::NotFinite { .. })));
        let inf = checked_pose(
            "lamp",
            [0.0, 1.0, 0.0],
            [f32::INFINITY, 0.0, 0.0, 1.0],
            bounds,
        );
        assert!(matches!(inf, Err(LevelError::NotFinite { .. })));
        // Tiny but not zero is still too short to give a direction.
        let tiny = checked_pose("lamp", [0.0, 1.0, 0.0], [1e-30, 0.0, 0.0, 0.0], bounds);
        assert!(matches!(tiny, Err(LevelError::ZeroRotation { .. })));
    }

    #[test]
    fn only_arrays_of_numbers_are_put_on_one_line() {
        assert_eq!(
            compact_number_arrays("{\"a\": [\n  1,\n  -2.5e-3\n], \"b\": [\n  {}\n]}"),
            "{\"a\": [1, -2.5e-3], \"b\": [\n  {}\n]}"
        );
        for kept in [
            r#""[1,  2]""#,
            r#""\"[1,  2]""#,
            r#""\\" [ {} ]"#,
            "\"[",
            "[",
            "[1",
        ] {
            assert_eq!(compact_number_arrays(kept), kept);
        }
        assert_eq!(compact_number_arrays("[\n]"), "[]");
    }
}
