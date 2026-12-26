//! The model files that the objects of a level show, each read once: the triangles of a model
//! as its nodes place them, one part for each material, ready to upload. Skinned meshes are
//! parts of their own, in the frame in which their bones take them (`rig`). A file that cannot
//! be used is remembered as that, with one line in the log. No GPU types.

use std::collections::BTreeMap;
use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use glam::{Mat3, Mat4, Vec3};
use rapier3d::prelude::SharedShape;

use crate::log;
#[cfg(feature = "editor")]
use crate::map::Markers;
use crate::model::{self, Model};
use crate::model_collider::ColliderKind;
use crate::model_object;
use crate::object::ModelRef;
use crate::rig::{Rig, influence};
use crate::texture::ImageRgba8;

/// The triangles of one material, skinned or not.
#[derive(Debug, Default)]
pub(crate) struct Part {
    /// Position and normal of each vertex, in the frame of the model.
    pub(crate) vertices: Vec<f32>,
    pub(crate) uvs: Vec<f32>,
    /// `rig::influence` of each vertex; empty in a part that no bone moves.
    pub(crate) influences: Vec<u8>,
    pub(crate) indices: Vec<u32>,
    /// Linear RGBA.
    pub(crate) colour: [f32; 4],
    /// Index into `Geometry::images`.
    pub(crate) image: Option<usize>,
    /// Which of `indices` come from which of `Geometry::nodes`, in their order.
    spans: Vec<(usize, Range<u32>)>,
}

/// A run of the indices of one of `Geometry::parts`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Slice {
    pub(crate) part: usize,
    pub(crate) indices: Range<u32>,
}

/// A node of the file, kept so that it can be drawn alone.
#[derive(Debug)]
struct Branch {
    name: Option<String>,
    /// Index into `Geometry::nodes`, smaller than that of this one.
    parent: Option<usize>,
}

/// The triangles that are only there to collide with (`Node::only_collides`), in the frame
/// of the model.
#[derive(Debug, Default)]
pub(crate) struct Collision {
    pub(crate) points: Vec<Vec3>,
    pub(crate) indices: Vec<u32>,
    /// Minimum and maximum corner.
    pub(crate) bounds: [Vec3; 2],
}

/// A model as it is drawn, and what collides in its place.
#[derive(Debug)]
pub(crate) struct Geometry {
    pub(crate) parts: Vec<Part>,
    pub(crate) images: Vec<ImageRgba8>,
    /// Minimum and maximum corner of what is drawn.
    pub(crate) bounds: [Vec3; 2],
    /// The nodes of the file, a parent before its children.
    nodes: Vec<Branch>,
    /// What moves the skinned parts; there if the file has a skin.
    pub(crate) rig: Option<Rig>,
    /// `None`: what is drawn is also what collides.
    pub(crate) collision: Option<Collision>,
    /// The start points and zones of a map.
    #[cfg(feature = "editor")]
    pub(crate) markers: Markers,
}

impl Geometry {
    /// What of `parts` is drawn for the node called `name` with all that hang on it, or for
    /// the whole file. The first node of that name that has something to draw counts; `None`
    /// if there is none. The vertices stay where the file has them.
    pub(crate) fn piece(&self, name: Option<&str>) -> Option<Vec<Slice>> {
        let Some(name) = name else {
            let whole = self.parts.iter().enumerate().map(|(part, of)| Slice {
                part,
                indices: 0..of.indices.len() as u32,
            });
            return Some(whole.collect());
        };
        let called = self.nodes.iter().enumerate();
        let called = called.filter(|(_, node)| node.name.as_deref() == Some(name));
        let mut under = vec![false; self.nodes.len()];
        for (top, _) in called {
            for (index, node) in self.nodes.iter().enumerate() {
                under[index] = index == top || node.parent.is_some_and(|parent| under[parent]);
            }
            let mut slices = Vec::new();
            for (part, of) in self.parts.iter().enumerate() {
                let spans = of.spans.iter().filter(|(node, _)| under[*node]);
                slices.extend(spans.map(|(_, indices)| Slice {
                    part,
                    indices: indices.clone(),
                }));
            }
            if !slices.is_empty() {
                return Some(slices);
            }
        }
        None
    }

    /// The names that `piece` knows.
    pub(crate) fn piece_names(&self) -> impl Iterator<Item = &str> {
        let mut drawn = vec![false; self.nodes.len()];
        for (node, _) in self.parts.iter().flat_map(|part| &part.spans) {
            drawn[*node] = true;
        }
        for (index, node) in self.nodes.iter().enumerate().rev() {
            if let Some(parent) = node.parent {
                drawn[parent] |= drawn[index];
            }
        }
        let nodes = self.nodes.iter().zip(drawn);
        nodes.filter_map(|(node, drawn)| node.name.as_deref().filter(|_| drawn))
    }
}

/// Length and time of the last change of a file; `None` without one.
type Stamp = Option<(u64, Option<SystemTime>)>;

/// One file that has been asked for.
#[derive(Debug)]
pub(crate) struct Loaded {
    path: Arc<str>,
    stamp: Stamp,
    /// Differs between any two reads.
    pub(crate) serial: u64,
    /// Why it cannot be drawn, else what is drawn.
    pub(crate) geometry: Result<Geometry, String>,
    /// The colliders made of it, by kind and scale; `None` where it gives none.
    shapes: Vec<(ColliderKind, u32, Option<SharedShape>)>,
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
    /// The `assets` folder that the models come from.
    pub(crate) fn assets(&self) -> Option<&std::path::Path> {
        self.assets.as_deref()
    }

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
                stamp: file.as_deref().and_then(stamp),
                serial: self.reads,
                geometry,
                shapes: Vec::new(),
            });
            self.loaded.len() - 1
        });
        &self.loaded[index]
    }

    /// The bones of the file at `path`, if it was read and has some.
    pub(crate) fn rig(&self, path: &str) -> Option<&Rig> {
        let loaded = self.loaded.iter().find(|loaded| *loaded.path == *path)?;
        loaded.geometry.as_ref().ok()?.rig.as_ref()
    }

    /// The collider kept with the file at `path`, if one of this kind and scale was made.
    pub(crate) fn shape(
        &self,
        path: &str,
        kind: ColliderKind,
        scale: f32,
    ) -> Option<&Option<SharedShape>> {
        let loaded = self.loaded.iter().find(|loaded| *loaded.path == *path)?;
        let wanted = (kind, scale.to_bits());
        let found = loaded.shapes.iter().find(|s| (s.0, s.1) == wanted)?;
        Some(&found.2)
    }

    /// Keeps a collider with the file at `path`, which has been read.
    pub(crate) fn keep_shape(
        &mut self,
        path: &str,
        kind: ColliderKind,
        scale: f32,
        shape: Option<SharedShape>,
    ) {
        if let Some(loaded) = self.loaded.iter_mut().find(|loaded| *loaded.path == *path) {
            loaded.shapes.push((kind, scale.to_bits(), shape));
        }
    }

    /// The model of the file at `path`, to make an object of; an error if it cannot be drawn
    /// or a level cannot hold it.
    pub(crate) fn model_ref(&mut self, path: &str) -> Result<ModelRef, String> {
        let path: Arc<str> = path.into();
        let bounds = match &self.load(&path).geometry {
            Ok(geometry) => geometry.bounds,
            Err(error) => return Err(error.clone()),
        };
        let model = ModelRef {
            path,
            bounds,
            animation: None,
        };
        model_object::check(&model)?;
        Ok(model)
    }

    /// What the file at `path` holds; an error if it cannot be drawn.
    #[cfg(feature = "editor")]
    pub(crate) fn geometry(&mut self, path: &str) -> Result<&Geometry, String> {
        self.load(&path.into())
            .geometry
            .as_ref()
            .map_err(Clone::clone)
    }

    /// Forgets the files that have changed, appeared or gone, so that they are read again;
    /// their paths.
    #[cfg_attr(
        not(feature = "editor"),
        allow(dead_code, reason = "only the editor places, and tests")
    )]
    pub(crate) fn forget_changed(&mut self) -> Vec<Arc<str>> {
        let assets = self.assets.as_deref();
        let mut changed = Vec::new();
        self.loaded.retain(|loaded| {
            let file = assets.map(|assets| assets.join(&*loaded.path));
            let same = file.as_deref().and_then(stamp) == loaded.stamp;
            if !same {
                changed.push(loaded.path.clone());
            }
            same
        });
        changed
    }

    fn file(&self, path: &str) -> Option<PathBuf> {
        Some(self.assets.as_ref()?.join(path))
    }
}

fn stamp(file: &Path) -> Stamp {
    let metadata = fs::metadata(file).ok()?;
    Some((metadata.len(), metadata.modified().ok()))
}

pub(crate) fn read(file: Option<&Path>) -> Result<Geometry, String> {
    let file = file.ok_or("there is no `assets` folder")?;
    let model = model::load(file).map_err(|error| error.to_string())?;
    for warning in &model.warnings {
        log::warning("assets", format_args!("{}: {warning}", file.display()));
    }
    bake(model)
}

/// The meshes of `model` where its nodes put them, joined by material. In a file with a skin
/// a mesh that is not skinned stays where its node was modelled, whatever a clip does.
fn bake(mut model: Model) -> Result<Geometry, String> {
    let rig = Rig::take(&mut model);
    let bounds = model.bounds.ok_or(match model.collision_bounds {
        Some(_) => {
            "all its meshes are called `col_...`, which are not drawn: nothing is left to see"
        }
        None => "it has no triangles",
    })?;
    let mut collision = model.collision_bounds.map(|bounds| Collision {
        bounds: [bounds.min, bounds.max],
        ..Collision::default()
    });
    let mut parts: BTreeMap<(Option<usize>, bool), Part> = BTreeMap::new();
    let mut world: Vec<Mat4> = Vec::with_capacity(model.nodes.len());
    for (number, node) in model.nodes.iter().enumerate() {
        let placed = node
            .parent
            .map_or(node.transform, |parent| world[parent] * node.transform);
        world.push(placed);
        let Some(mesh) = node.mesh.and_then(|mesh| model.meshes.get(mesh)) else {
            continue;
        };
        // A skinned mesh stays in its own frame.
        let placed = node.mesh_placement(placed);
        if node.only_collides()
            && let Some(collision) = &mut collision
        {
            for primitive in &mesh.primitives {
                let first = collision.points.len() as u32;
                let points = primitive.positions.iter();
                let points = points.map(|p| placed.transform_point3(Vec3::from(*p)));
                collision.points.extend(points);
                let indices = primitive.indices.iter().map(|index| first + index);
                collision.indices.extend(indices);
            }
            continue;
        }
        let turn = Mat3::from_mat4(placed).inverse().transpose();
        for primitive in &mesh.primitives {
            let part = parts
                .entry((primitive.material, node.skinned))
                .or_insert_with(|| {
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
            if node.skinned {
                let influences = primitive.joints.iter().zip(&primitive.weights);
                part.influences
                    .extend(influences.flat_map(|(&joints, &weights)| influence(joints, weights)));
            }
            let begin = part.indices.len() as u32;
            part.indices
                .extend(primitive.indices.iter().map(|index| first + index));
            part.spans.push((number, begin..part.indices.len() as u32));
        }
    }
    #[cfg(feature = "editor")]
    let markers = Markers::of(&model.nodes, &world);
    let nodes = model.nodes.into_iter().map(|node| Branch {
        name: node.name,
        parent: node.parent,
    });
    Ok(Geometry {
        #[cfg(feature = "editor")]
        markers,
        nodes: nodes.collect(),
        rig,
        collision,
        parts: parts
            .into_values()
            .filter(|p| !p.indices.is_empty())
            .collect(),
        images: model.images,
        bounds: [bounds.min, bounds.max],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assets() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets")
    }

    #[test]
    fn the_sample_crate_is_read_once_and_stands_on_its_bottom() {
        let mut library = ModelLibrary::new(Some(assets()));
        let model = library.model_ref("models/crate.glb").expect("it loads");
        assert_eq!(model.bounds, [Vec3::splat(-0.5), Vec3::splat(0.5)]);
        let serial = library.load(&model.path).serial;
        library.forget_changed();
        assert_eq!(library.load(&model.path).serial, serial);
        let Ok(geometry) = &library.load(&model.path).geometry else {
            panic!("it loads");
        };
        assert_eq!(geometry.parts.len(), 1);
        assert_eq!(geometry.parts[0].indices.len(), 36);
        assert_eq!(geometry.images.len(), 1);
        assert!(geometry.rig.is_none() && geometry.parts[0].influences.is_empty());
    }

    #[test]
    fn a_character_has_bones_and_eight_bytes_for_each_vertex() {
        let mut library = ModelLibrary::new(Some(assets()));
        let loaded = library.load(&"models/soldier_rigged.glb".into());
        let geometry = loaded.geometry.as_ref().expect("it loads");
        let rig = geometry.rig.as_ref().expect("bones");
        assert_eq!((rig.joints(), rig.clip_names().count()), (36, 7));
        let [part] = &geometry.parts[..] else {
            panic!("one mesh of one material");
        };
        assert_eq!(part.vertices.len() / 6 * 8, part.influences.len());
    }

    #[test]
    fn the_parts_of_a_rifle_share_one_part_and_one_texture() {
        let mut library = ModelLibrary::new(Some(assets()));
        for file in ["models/rifle_parts.glb", "models/raider_rifle_parts.glb"] {
            let loaded = library.load(&file.into());
            let geometry = loaded.geometry.as_ref().expect("it loads");
            assert_eq!((geometry.parts.len(), geometry.images.len()), (1, 1));
            let mut names: Vec<_> = geometry.piece_names().collect();
            names.sort_unstable();
            assert_eq!(names, ["magazine", "rifle"]);
            let whole = geometry.parts[0].indices.len() as u32;
            let mut slices: Vec<_> = names
                .iter()
                .flat_map(|name| geometry.piece(Some(name)).expect("drawn"))
                .collect();
            slices.sort_by_key(|slice| slice.indices.start);
            let [one, other] = &slices[..] else {
                panic!("a run for each: {slices:?}");
            };
            assert_eq!((one.indices.start, other.indices.end), (0, whole));
            assert_eq!(one.indices.end, other.indices.start);
            assert_eq!(
                geometry.piece(None).expect("all"),
                [Slice {
                    part: 0,
                    indices: 0..whole
                }]
            );
            assert_eq!(geometry.piece(Some("Rifle")), None);
        }
    }

    #[test]
    fn a_node_comes_with_its_children() {
        let branch = |name: &str, parent| Branch {
            name: Some(name.to_string()),
            parent,
        };
        let spans = vec![(1, 0..3), (2, 3..6), (3, 6..9)];
        let geometry = Geometry {
            parts: vec![Part {
                indices: vec![0; 9],
                spans,
                ..Part::default()
            }],
            images: Vec::new(),
            bounds: [Vec3::ZERO; 2],
            nodes: vec![
                branch("empty", None),
                branch("top", None),
                branch("other", None),
                branch("child", Some(1)),
            ],
            rig: None,
            collision: None,
            #[cfg(feature = "editor")]
            markers: Markers::default(),
        };
        let runs = |name| {
            let slices = geometry.piece(Some(name))?;
            let runs = slices.into_iter().map(|s| (s.indices.start, s.indices.end));
            Some(runs.collect::<Vec<_>>())
        };
        assert_eq!(runs("top"), Some(vec![(0, 3), (6, 9)]));
        assert_eq!(runs("child"), Some(vec![(6, 9)]));
        assert_eq!(runs("empty"), None);
        let names: Vec<_> = geometry.piece_names().collect();
        assert_eq!(names, ["top", "other", "child"]);
    }

    #[test]
    fn a_missing_or_broken_file_is_an_error_until_it_changes() {
        let name = format!("arngine-model-library-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        fs::create_dir_all(&dir).expect("made");
        let mut library = ModelLibrary::new(Some(dir.clone()));
        assert!(library.model_ref("a.glb").is_err());
        fs::write(dir.join("a.glb"), b"no model").expect("written");
        let serial = library.load(&"a.glb".into()).serial;
        library.forget_changed();
        assert_ne!(library.load(&"a.glb".into()).serial, serial);
        assert!(library.model_ref("a.glb").is_err());
        let _ = fs::remove_dir_all(dir);
    }
}
