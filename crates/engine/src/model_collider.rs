//! The collider of a model object: the box of its level file, or the convex hull or the
//! triangle mesh of its model file. A shape is made from the file alone, so it is the same
//! in every run. Without the file, or with one that is too large or has no volume, it is
//! the box. No GPU types: headless runs make the same shapes.

use std::sync::Arc;

use glam::Vec3;
use rapier3d::prelude::{SharedShape, TriMeshFlags};

use crate::base::to_rapier;
use crate::log;
use crate::model_library::{Geometry, ModelLibrary};
use crate::model_object;
use crate::object::{ModelRef, Values};
use crate::obstacle::ObstacleKind;
use crate::world::SolidSpec;

/// The most triangles of a mesh collider.
const MAX_MESH_TRIANGLES: usize = 50_000;
/// The most vertices a convex hull is made of.
const MAX_HULL_VERTICES: usize = 100_000;
/// The thinnest a box collider is, as half a side (m).
const MIN_HALF: f32 = 0.01;
/// The mass of a movable model for each cubic metre of its box (kg): that of a light crate.
const DENSITY: f32 = 100.0;
/// The least and the most that a movable model weighs (kg).
const MASS: (f32, f32) = (5.0, 2000.0);

/// What a model collides as: the choices of its property, in their order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ColliderKind {
    /// The box around the model.
    #[default]
    Box,
    /// The model wrapped tight, without hollows.
    Hull,
    /// Every triangle of the model; a movable one gets the hull instead.
    Mesh,
}

impl ColliderKind {
    fn of(values: &Values) -> Self {
        match values.choice(model_object::COLLIDER) {
            1 => Self::Hull,
            2 => Self::Mesh,
            _ => Self::Box,
        }
    }
}

/// Whether an object with these values is moved by forces.
pub(crate) fn moves(values: &Values) -> bool {
    values.choice(model_object::MOTION) == 1
}

/// The body of an object with these values; `None` for an object that is no model.
pub(crate) fn solid(library: &mut ModelLibrary, values: &Values) -> Option<SolidSpec> {
    let model = values.model()?;
    let scale = model_object::scale(values);
    let bounds = model.bounds.map(|corner| corner * scale);
    let moves = moves(values);
    // A mesh is hollow, which nothing that moves can be: it gets the hull.
    let kind = match ColliderKind::of(values) {
        ColliderKind::Mesh if moves => ColliderKind::Hull,
        kind => kind,
    };
    let shaped = match kind {
        ColliderKind::Box => None,
        kind => shaped(library, model, kind, scale),
    };
    let [min, max] = bounds;
    let (shape, offset, is_box) = match shaped {
        Some(shape) => (shape, Vec3::ZERO, false),
        None => {
            let half = ((max - min) * 0.5).max(Vec3::splat(MIN_HALF));
            let shape = SharedShape::cuboid(half.x, half.y, half.z);
            (shape, (min + max) * 0.5, true)
        }
    };
    let size = max - min;
    let mass = moves.then(|| (size.x * size.y * size.z * DENSITY).clamp(MASS.0, MASS.1));
    // The surface of a wall.
    let surface = ObstacleKind::Wall.prop();
    Some(SolidSpec {
        shape,
        offset,
        bounds,
        is_box,
        friction: surface.friction,
        restitution: surface.restitution,
        mass,
    })
}

/// The hull or the mesh of the file of `model` at `scale`, kept with the file for the next
/// object like it; `None` if the file gives none, with a line in the log.
fn shaped(
    library: &mut ModelLibrary,
    model: &ModelRef,
    kind: ColliderKind,
    scale: f32,
) -> Option<SharedShape> {
    let path: &Arc<str> = &model.path;
    if let Some(shape) = library.shape(path, kind, scale) {
        return shape.clone();
    }
    let shape = match &library.load(path).geometry {
        Ok(geometry) => build(geometry, kind, scale),
        // The library has said why.
        Err(_) => Err("the file cannot be read"),
    };
    if let Err(why) = shape {
        log::warning("assets", format_args!("model {path}: {why}; it gets a box"));
    }
    let shape = shape.ok();
    library.keep_shape(path, kind, scale, shape.clone());
    shape
}

fn build(geometry: &Geometry, kind: ColliderKind, scale: f32) -> Result<SharedShape, &'static str> {
    let vertices: usize = geometry.parts.iter().map(|p| p.vertices.len() / 6).sum();
    let triangles: usize = geometry.parts.iter().map(|p| p.indices.len() / 3).sum();
    match kind {
        ColliderKind::Hull if vertices > MAX_HULL_VERTICES => {
            return Err("it has too many vertices for a hull");
        }
        ColliderKind::Mesh if triangles > MAX_MESH_TRIANGLES => {
            return Err("it has too many triangles for a mesh collider");
        }
        _ => {}
    }
    let mut points = Vec::with_capacity(vertices);
    let mut faces = Vec::new();
    for part in &geometry.parts {
        let first = points.len() as u32;
        points.extend(
            part.vertices
                .as_chunks::<6>()
                .0
                .iter()
                .map(|v| to_rapier(Vec3::new(v[0], v[1], v[2]) * scale)),
        );
        if kind == ColliderKind::Mesh {
            let (triangles, _) = part.indices.as_chunks::<3>();
            faces.extend(triangles.iter().map(|t| t.map(|index| first + index)));
        }
    }
    match kind {
        // A box needs no file.
        ColliderKind::Box => Err("a box needs no shape"),
        ColliderKind::Hull => SharedShape::convex_hull(&points).ok_or("it has no volume"),
        ColliderKind::Mesh => {
            // Contacts do not catch on the edges between triangles, from either side.
            let flags = TriMeshFlags::FIX_INTERNAL_EDGES_TWO_SIDED
                | TriMeshFlags::DELETE_DEGENERATE_TRIANGLES;
            SharedShape::trimesh_with_flags(points, faces, flags)
                .map_err(|_| "its triangles make no mesh")
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::object::Value;

    fn values(path: &str, collider: usize, scale: i32) -> Values {
        let model = ModelRef {
            path: path.into(),
            bounds: [Vec3::splat(-0.5), Vec3::splat(0.5)],
        };
        Values::new(vec![
            (model_object::SCALE, Value::Integer(scale)),
            (model_object::COLLIDER, Value::Choice(collider)),
            (model_object::MOTION, Value::Choice(0)),
        ])
        .with_model(Some(model))
    }

    fn assets() -> ModelLibrary {
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        ModelLibrary::new(Some(assets))
    }

    #[test]
    fn each_kind_of_collider_comes_from_the_box_or_the_file() {
        let mut library = assets();
        for (collider, is_box) in [(0, true), (1, false), (2, false)] {
            let values = values("models/crate.glb", collider, 200);
            let spec = solid(&mut library, &values).expect("a model");
            assert_eq!(spec.is_box, is_box);
            let aabb = spec.shape.compute_local_aabb();
            assert_eq!(aabb.maxs.x, 1.0);
        }
    }

    #[test]
    fn a_movable_model_has_a_mass_from_its_size_and_is_never_hollow() {
        let mut library = assets();
        for (scale, mass) in [(100, 100.0), (200, 800.0), (10, 5.0), (1000, 2000.0)] {
            let mut values = values("models/crate.glb", 2, scale);
            assert!(
                solid(&mut library, &values)
                    .expect("a model")
                    .mass
                    .is_none()
            );
            values.set(model_object::MOTION, Value::Choice(1));
            let spec = solid(&mut library, &values).expect("a model");
            assert_eq!(spec.mass, Some(mass));
            assert!(spec.shape.as_convex_polyhedron().is_some());
        }
    }

    #[test]
    fn a_missing_file_gives_the_box() {
        let mut library = assets();
        for collider in [1, 2] {
            let values = values("models/none.glb", collider, 100);
            let spec = solid(&mut library, &values).expect("a model");
            assert!(spec.is_box);
            assert!(spec.shape.as_cuboid().is_some());
        }
    }
}
