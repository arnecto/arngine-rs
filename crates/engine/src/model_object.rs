//! A model file as an object of a level: its kind, group and the engine's catalog of the
//! scene (the obstacles and the models). The object names its file relative to `assets` and
//! keeps the box of the model at the size of the file (`object::ModelRef`), so that a level
//! loads, is checked and is picked without the file. Its body is made by
//! `model_collider`.

use glam::Vec3;

use crate::object::{
    CUBE_ICON, Catalog, Choice, Group, ModelRef, ObjectKind, Property, PropertyKind, Section,
    Stands, Turns, Value, Values,
};
use crate::obstacle::{self, ObstacleKind};

/// The name of the kind in level files.
pub(crate) const KIND_NAME: &str = "model";
/// The size of an object in percent of the size of its file.
pub(crate) const SCALE: &str = "scale";
/// What an object collides as (`model_collider::ColliderKind`).
pub(crate) const COLLIDER: &str = "collider";
/// Whether an object stands still or is moved by forces.
pub(crate) const MOTION: &str = "motion";
/// The clip that the level loops on the model (`ModelRef::animation`). Not one of
/// `SECTIONS`: its choices are those of the file, and without one nothing is written.
pub(crate) const ANIMATION: &str = "animation";
/// The title of the section of the inspector, which also shows the clip.
pub(crate) const TITLE: &str = "Model";
const MAX_CLIP_CHARS: usize = 200;
/// The most model objects a level can hold.
pub(crate) const MAX_MODELS: usize = 500;
const MAX_PATH_CHARS: usize = 200;
/// How far from its origin a model may reach along each axis, in metres at scale 100.
pub(crate) const MAX_EXTENT: f32 = 100.0;

pub(crate) const GROUP: Group = Group {
    title: "MODELS",
    many: "models",
    icon: CUBE_ICON,
    least: 0,
    most: MAX_MODELS,
    needed: "",
};

const COLLIDERS: &[Choice] = &[
    Choice {
        name: "box",
        label: "Box",
        hint: "The box around the model",
    },
    Choice {
        name: "hull",
        label: "Hull",
        hint: "The model wrapped tight, without hollows",
    },
    Choice {
        name: "mesh",
        label: "Mesh",
        hint: "Every triangle of the model",
    },
];

const MOTIONS: &[Choice] = &[
    Choice {
        name: "still",
        label: "Still",
        hint: "Nothing moves it",
    },
    Choice {
        name: "movable",
        label: "Movable",
        hint: "It can be pushed; a mesh collider acts as a hull",
    },
];

const SECTIONS: &[Section] = &[Section {
    title: TITLE,
    properties: &[
        Property {
            name: SCALE,
            label: "Scale %",
            hint: "Size in percent of the size in the file",
            kind: PropertyKind::Integer {
                least: 10,
                most: 1000,
                drag: 1.0,
            },
            default: Value::Integer(100),
        },
        Property {
            name: COLLIDER,
            label: "Collider",
            hint: "What other things collide with",
            kind: PropertyKind::Choice(COLLIDERS),
            default: Value::Choice(0),
        },
        Property {
            name: MOTION,
            label: "Motion",
            hint: "Whether forces move it; weighed by its size",
            kind: PropertyKind::Choice(MOTIONS),
            default: Value::Choice(0),
        },
    ],
}];

/// The kind of a model object; `group` is the place of `GROUP` in `Catalog::groups`.
pub(crate) const fn kind(group: usize) -> ObjectKind {
    ObjectKind {
        name: KIND_NAME,
        group,
        turns: Turns::Free,
        stands: Stands::AtPoint,
        sections: SECTIONS,
        called: |_| KIND_NAME,
        bounds,
    }
}

/// The catalog of a scene that no module adds to: the obstacles and the models. Models have
/// no entry in the Add menu, as each needs a file.
pub(crate) static CATALOG: Catalog = Catalog {
    groups: &[obstacle::GROUP, GROUP],
    kinds: &[
        ObstacleKind::Wall.object_kind(0),
        ObstacleKind::Pillar.object_kind(0),
        ObstacleKind::Ramp.object_kind(0),
        ObstacleKind::ThinPillar.object_kind(0),
        ObstacleKind::NarrowBarrier.object_kind(0),
        ObstacleKind::LowBlock.object_kind(0),
        kind(1),
    ],
    additions: obstacle::CATALOG.additions,
    older: None,
    objects: obstacle::CATALOG.objects,
    keys: "",
};

/// How much larger than its file an object with these values is.
pub(crate) fn scale(values: &Values) -> f32 {
    match values.integer(SCALE) {
        0 => 1.0,
        percent => percent as f32 / 100.0,
    }
}

/// The box of an object with these values, in its own frame.
fn bounds(values: &Values) -> [Vec3; 2] {
    let factor = scale(values);
    values.model().map_or([Vec3::ZERO; 2], |model| {
        model.bounds.map(|corner| corner * factor)
    })
}

/// Why `path` cannot name a file below a folder of the assets.
pub(crate) fn check_relative(path: &str) -> Result<(), &'static str> {
    if path.is_empty() || path.chars().count() > MAX_PATH_CHARS {
        return Err("the path must be of 1 to 200 characters");
    }
    if path
        .chars()
        .any(|c| c.is_control() || c == '\\' || c == ':')
    {
        return Err("the path must be relative to `assets`, with `/`");
    }
    if path
        .split('/')
        .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return Err("the path must stay inside `assets`");
    }
    Ok(())
}

/// Why `path` cannot name a model below `assets`.
pub(crate) fn check_path(path: &str) -> Result<(), &'static str> {
    check_relative(path)?;
    let lower = path.to_ascii_lowercase();
    if !(lower.ends_with(".glb") || lower.ends_with(".gltf")) {
        return Err("the file must be a .glb or .gltf");
    }
    Ok(())
}

/// Whether a level can name a clip so.
pub(crate) fn is_clip_name(name: &str) -> bool {
    !name.is_empty()
        && name.chars().count() <= MAX_CLIP_CHARS
        && !name.chars().any(char::is_control)
}

/// Why `model` cannot be that of an object.
pub(crate) fn check(model: &ModelRef) -> Result<(), String> {
    check_path(&model.path)?;
    if model
        .animation
        .as_deref()
        .is_some_and(|clip| !is_clip_name(clip))
    {
        return Err("the name of the animation must be a line of 1 to 200 characters".to_string());
    }
    let [min, max] = model.bounds;
    let within = |v: Vec3| v.is_finite() && v.abs().max_element() <= MAX_EXTENT;
    if !(within(min) && within(max) && min.cmple(max).all()) {
        return Err(format!(
            "the box of the model must lie within {MAX_EXTENT} m of its origin"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(path: &str, max: f32) -> ModelRef {
        ModelRef {
            path: path.into(),
            bounds: [Vec3::splat(-1.0), Vec3::splat(max)],
            animation: None,
        }
    }

    #[test]
    fn a_path_stays_inside_assets() {
        assert!(check(&model("models/crate.glb", 1.0)).is_ok());
        for bad in [
            "",
            "/models/a.glb",
            "../a.glb",
            "models/../../a.glb",
            "models\\a.glb",
            "C:/a.glb",
            "models//a.glb",
            "./a.glb",
            "models/a.png",
        ] {
            assert!(check(&model(bad, 1.0)).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_box_is_finite_and_limited() {
        for bad in [f32::NAN, f32::INFINITY, 101.0, -2.0] {
            assert!(check(&model("a.glb", bad)).is_err(), "{bad}");
        }
    }
}
