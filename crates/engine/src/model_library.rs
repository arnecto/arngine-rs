//! The model files that the objects of a level show, each read once: the triangles of a model
//! as its nodes place them, one part for each material, ready to upload. A file that cannot
//! be used is remembered as that, with one line in the log. No GPU types.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use glam::{Mat3, Mat4, Vec3};

use crate::log;
use crate::model::{self, Model};
use crate::texture::ImageRgba8;

/// The triangles of one material.
#[derive(Debug, Default)]
pub(crate) struct Part {
    /// Position and normal of each vertex, in the frame of the model.
    pub(crate) vertices: Vec<f32>,
    pub(crate) uvs: Vec<f32>,
    pub(crate) indices: Vec<u32>,
    /// Linear RGBA.
    pub(crate) colour: [f32; 4],
    /// Index into `Geometry::images`.
    pub(crate) image: Option<usize>,
}

/// A model as it is drawn.
#[derive(Debug)]
pub(crate) struct Geometry {
    pub(crate) parts: Vec<Part>,
    pub(crate) images: Vec<ImageRgba8>,
}

/// One file that has been asked for.
#[derive(Debug)]
pub(crate) struct Loaded {
    path: Arc<str>,
    /// Differs between any two reads.
    pub(crate) serial: u64,
    /// Why it cannot be drawn, else what is drawn.
    pub(crate) geometry: Result<Geometry, String>,
}

/// See the module's description.
#[derive(Debug, Default)]
pub(crate) struct ModelLibrary {
    /// The `assets` folder.
    assets: Option<PathBuf>,
    loaded: Vec<Loaded>,
    reads: u64,
}

impl ModelLibrary {
    pub(crate) fn new(assets: Option<PathBuf>) -> Self {
        Self {
            assets,
            ..Self::default()
        }
    }

    /// The file at `path` below `assets`, read now if it was not yet.
    pub(crate) fn load(&mut self, path: &Arc<str>) -> &Loaded {
        let found = self.loaded.iter().position(|loaded| loaded.path == *path);
        let index = found.unwrap_or_else(|| {
            self.reads += 1;
            let file = self.file(path);
            let geometry = read(file.as_deref());
            if let Err(error) = &geometry {
                log::error("assets", format_args!("model {path}: {error}"));
            }
            self.loaded.push(Loaded {
                path: path.clone(),
                serial: self.reads,
                geometry,
            });
            self.loaded.len() - 1
        });
        &self.loaded[index]
    }

    fn file(&self, path: &str) -> Option<PathBuf> {
        Some(self.assets.as_ref()?.join(path))
    }
}

fn read(file: Option<&Path>) -> Result<Geometry, String> {
    let file = file.ok_or("there is no `assets` folder")?;
    let model = model::load(file).map_err(|error| error.to_string())?;
    for warning in &model.warnings {
        log::warning("assets", format_args!("{}: {warning}", file.display()));
    }
    bake(model)
}

/// The meshes of `model` where its nodes put them, joined by material.
fn bake(model: Model) -> Result<Geometry, String> {
    model.bounds.ok_or("it has no triangles")?;
    let mut parts: BTreeMap<Option<usize>, Part> = BTreeMap::new();
    let mut world: Vec<Mat4> = Vec::with_capacity(model.nodes.len());
    for node in &model.nodes {
        let placed = node
            .parent
            .map_or(node.transform, |parent| world[parent] * node.transform);
        world.push(placed);
        let Some(mesh) = node.mesh.and_then(|mesh| model.meshes.get(mesh)) else {
            continue;
        };
        let turn = Mat3::from_mat4(placed).inverse().transpose();
        for primitive in &mesh.primitives {
            let part = parts.entry(primitive.material).or_insert_with(|| {
                let material = primitive.material.and_then(|m| model.materials.get(m));
                Part {
                    colour: material.map_or([1.0; 4], |m| m.base_color),
                    image: material.and_then(|m| m.base_color_texture),
                    ..Part::default()
                }
            });
            // Positions and normals take six floats a vertex.
            let first = (part.vertices.len() / 6) as u32;
            for (position, normal) in primitive.positions.iter().zip(&primitive.normals) {
                let position = placed.transform_point3(Vec3::from(*position));
                let normal = (turn * Vec3::from(*normal)).normalize_or(Vec3::Y);
                part.vertices.extend_from_slice(&position.to_array());
                part.vertices.extend_from_slice(&normal.to_array());
            }
            part.uvs.extend(primitive.uvs.iter().flatten());
            part.indices
                .extend(primitive.indices.iter().map(|index| first + index));
        }
    }
    Ok(Geometry {
        parts: parts
            .into_values()
            .filter(|p| !p.indices.is_empty())
            .collect(),
        images: model.images,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_file_is_an_error() {
        let mut library = ModelLibrary::new(Some(std::env::temp_dir()));
        let loaded = library.load(&"arngine-no-such-model.glb".into());
        assert!(loaded.geometry.is_err());
    }
}
