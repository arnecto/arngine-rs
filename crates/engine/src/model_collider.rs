//! The collider of a model object: the box of its level file, or the convex hull or the
//! triangle mesh of its model file. If the file has meshes that only collide (`col_...`),
//! hull and mesh are made of these alone. A shape is made from the file alone, so it is the
//! same in every run. Without the file, or with one that is too large or has no volume, it
//! is the box. No GPU types: headless runs make the same shapes.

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
pub(crate) const MAX_MESH_TRIANGLES: usize = 50_000;
/// The most vertices a convex hull is made of.
const MAX_HULL_VERTICES: usize = 100_000;
/// The farthest from the origin that a point of a shape may be (m): that of the largest
/// model at the largest scale. A file may have grown since it was placed.
const MAX_REACH: f32 = 1000.0;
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
    // What only collides may reach farther than what is seen.
    let reach = if is_box {
        None
    } else {
        collision_bounds(library, model)
    };
    let bounds = reach.map_or(bounds, |[low, high]| {
        [min.min(low * scale), max.max(high * scale)]
    });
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

/// The box around the meshes of the file of `model` that only collide.
fn collision_bounds(library: &mut ModelLibrary, model: &ModelRef) -> Option<[Vec3; 2]> {
    let geometry = library.load(&model.path).geometry.as_ref().ok()?;
    Some(geometry.collision.as_ref()?.bounds)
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

/// Makes the mesh of the file at `path` at `scale` and keeps it for the objects that want
/// it; an error says why there is none.
#[cfg(feature = "editor")]
pub(crate) fn prepare_mesh(
    library: &mut ModelLibrary,
    path: &Arc<str>,
    scale: f32,
) -> Result<(), &'static str> {
    let kind = ColliderKind::Mesh;
    let known = library.shape(path, kind, scale);
    if let Some(Some(_)) = known {
        return Ok(());
    }
    let is_new = known.is_none();
    let shape = match &library.load(path).geometry {
        Ok(geometry) => build(geometry, kind, scale),
        Err(_) => Err("the file cannot be read"),
    };
    let made = shape.as_ref().map(drop).map_err(|&why| why);
    if is_new {
        library.keep_shape(path, kind, scale, shape.ok());
    }
    made
}

/// The points and the corners of the triangles that things collide with, at `scale`.
fn surface(geometry: &Geometry, scale: f32) -> (Vec<Vec3>, Vec<[u32; 3]>) {
    if let Some(collision) = &geometry.collision {
        let points = collision.points.iter().map(|&point| point * scale);
        let (triangles, _) = collision.indices.as_chunks::<3>();
        return (points.collect(), triangles.to_vec());
    }
    let (mut points, mut faces) = (Vec::new(), Vec::new());
    for part in &geometry.parts {
        let first = points.len() as u32;
        let vertices = part.vertices.as_chunks::<6>().0.iter();
        points.extend(vertices.map(|v| Vec3::new(v[0], v[1], v[2]) * scale));
        let (triangles, _) = part.indices.as_chunks::<3>();
        faces.extend(triangles.iter().map(|t| t.map(|index| first + index)));
    }
    (points, faces)
}

/// How many vertices and triangles `surface` gives.
fn surface_size(geometry: &Geometry) -> (usize, usize) {
    match &geometry.collision {
        Some(collision) => (collision.points.len(), collision.indices.len() / 3),
        None => geometry.parts.iter().fold((0, 0), |(v, t), part| {
            (v + part.vertices.len() / 6, t + part.indices.len() / 3)
        }),
    }
}

/// How many triangles a mesh collider of the model has.
#[cfg(feature = "editor")]
pub(crate) fn mesh_triangles(geometry: &Geometry) -> usize {
    surface_size(geometry).1
}

fn build(geometry: &Geometry, kind: ColliderKind, scale: f32) -> Result<SharedShape, &'static str> {
    let (vertices, triangles) = surface_size(geometry);
    match kind {
        ColliderKind::Hull if vertices > MAX_HULL_VERTICES => {
            return Err("it has too many vertices for a hull");
        }
        ColliderKind::Mesh if triangles > MAX_MESH_TRIANGLES => {
            return Err("it has too many triangles for a mesh collider");
        }
        _ => {}
    }
    let (points, faces) = surface(geometry, scale);
    let near = |point: &Vec3| point.abs().cmple(Vec3::splat(MAX_REACH)).all();
    if !points.iter().all(near) {
        return Err("it reaches too far from its origin");
    }
    let points: Vec<_> = points.into_iter().map(to_rapier).collect();
    match kind {
        // A box needs no file.
        ColliderKind::Box => Err("a box needs no shape"),
        ColliderKind::Hull => SharedShape::convex_hull(&points).ok_or("it has no volume"),
        ColliderKind::Mesh => {
            // Contacts do not catch on the edges between triangles, from either side.
            let flags = TriMeshFlags::FIX_INTERNAL_EDGES_TWO_SIDED
                | TriMeshFlags::DELETE_DEGENERATE_TRIANGLES;
            let shape = SharedShape::trimesh_with_flags(points, faces, flags)
                .map_err(|_| "its triangles make no mesh")?;
            // Triangles without an area have been left out.
            let empty = shape.as_trimesh().is_none_or(|m| m.indices().is_empty());
            (!empty).then_some(shape).ok_or("no triangle has an area")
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
            animation: None,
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
