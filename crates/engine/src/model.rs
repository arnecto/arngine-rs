//! A whole glTF 2.0 model (`.gltf` or `.glb`) as engine data: the node tree of the default
//! (or first) scene, its meshes, materials, base colour textures, skin, animation clips and
//! bounds. +y is up and lengths are metres, as in glTF. Nothing here draws or plays; `rig`
//! makes poses of the skin and the clips.
//!
//! A file is untrusted input: loading never panics and never runs without bound. The `gltf`
//! crate only splits the GLB container, reads the JSON and decodes data URIs and images;
//! indices, ranges and files are checked here, because its accessors panic on some broken
//! files. The same files give the same data on every system.
//!
//! A node called `col_...` holds triangles that things collide with and that are not drawn
//! (`Node::only_collides`). The names that a map has beside these are read in `map`.

mod animation;
mod geometry;
mod images;
mod skin;
#[cfg(test)]
mod skin_tests;
mod source;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::Path;

use glam::{Mat4, Quat, Vec3};
use gltf::json;

use crate::texture::ImageRgba8;

pub(crate) use animation::{Clip, JointTracks, Track};
pub(crate) use skin::Skin;

/// The largest model file, and the largest file it refers to: far above a detailed model
/// with its textures, small enough to hold in memory twice.
const MAX_FILE_BYTES: u64 = 128 << 20;
/// All buffers of a model together: many buffers may name the same file.
const MAX_BUFFER_BYTES: usize = 256 << 20;
/// Objects, lists and list entries of the JSON: a small text such as `{},{},{}` becomes
/// structures a hundred times its size.
const MAX_JSON_VALUES: usize = 2_000_000;
/// Triangles, both as stored and as placed by the nodes: more than the renderer draws in a
/// frame on the reference machine.
const MAX_TRIANGLES: usize = 2_000_000;
/// Vertices, both as stored and as placed by the nodes: bounds the memory and the time of
/// the bounds.
const MAX_VERTICES: usize = 4_000_000;
/// Nodes of a file: a model has some hundreds.
const MAX_NODES: usize = 10_000;
/// The widest or highest texture: the limit of `wgpu`'s default device.
const MAX_TEXTURE_SIDE: u32 = 8192;
/// Texels of all textures of a model: 256 MiB as RGBA8.
const MAX_TEXELS: u64 = 1 << 26;
/// Images that are read for a model, so that a list of broken ones does not take forever.
const MAX_IMAGES: usize = 256;
/// Encoded bytes of all images of a model: many images may name the same file.
const MAX_IMAGE_BYTES: usize = 256 << 20;
/// Warnings that are kept.
const MAX_WARNINGS: usize = 100;
/// Joints of a skin: a joint number of a vertex is one byte, and a pose is small.
const MAX_JOINTS: usize = 128;
/// Animation clips of a file.
const MAX_CLIPS: usize = 64;
/// The longest clip.
const MAX_CLIP_SECONDS: f32 = 600.0;
/// Keys of all channels of all clips of a file.
const MAX_KEYS: usize = 2_000_000;

/// A loaded model.
#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    /// The nodes of the scene, a parent before its children.
    pub nodes: Vec<Node>,
    /// The meshes that the nodes use, in the order of the file.
    pub meshes: Vec<Mesh>,
    /// The materials of the file, in its order.
    pub materials: Vec<Material>,
    /// The base colour textures of the materials.
    pub images: Vec<ImageRgba8>,
    /// What moves the skinned meshes; `None` if no node of the scene is skinned.
    pub skin: Option<Skin>,
    /// The animations of the skin, in the order of the file.
    pub clips: Vec<Clip>,
    /// Around every mesh that is drawn, where its nodes put it (a skinned one in the pose it
    /// was modelled in); `None` if there is no triangle.
    pub bounds: Option<Bounds>,
    /// The same around the meshes that only collide.
    pub collision_bounds: Option<Bounds>,
    /// What was left out, for the person who made the model.
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub name: Option<String>,
    /// Relative to the parent.
    pub transform: Mat4,
    /// Index into `Model::nodes`.
    pub parent: Option<usize>,
    /// Index into `Model::meshes`.
    pub mesh: Option<usize>,
    /// The mesh is moved by the joints of `Model::skin`, not by this node.
    pub skinned: bool,
}

/// What the name of a node begins with whose mesh only collides.
const COLLISION_PREFIX: &str = "col_";

impl Node {
    /// Where the mesh of this node lies, for a node that `world` places: glTF ignores the
    /// transforms above a skinned mesh, which its joints alone move.
    pub(crate) fn mesh_placement(&self, world: Mat4) -> Mat4 {
        if self.skinned { Mat4::IDENTITY } else { world }
    }

    /// Whether the mesh of this node is only there to collide with and is not drawn: that of
    /// a node called `col_...`, in capitals or not.
    pub fn only_collides(&self) -> bool {
        self.mesh.is_some() && self.name_after(COLLISION_PREFIX).is_some()
    }

    /// What follows `prefix` in the name, if the name begins with it, in capitals or not.
    pub(crate) fn name_after(&self, prefix: &str) -> Option<&str> {
        let name = self.name.as_deref()?;
        let start = name.get(..prefix.len())?;
        start
            .eq_ignore_ascii_case(prefix)
            .then(|| &name[prefix.len()..])
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mesh {
    pub name: Option<String>,
    pub primitives: Vec<Primitive>,
}

/// A triangle list in the space of its mesh.
#[derive(Clone, Debug, PartialEq)]
pub struct Primitive {
    pub positions: Vec<[f32; 3]>,
    /// One per position. Where the file has none: the area-weighted mean of the normals of
    /// the triangles around the vertex, so flat where vertices are not shared.
    pub normals: Vec<[f32; 3]>,
    /// `TEXCOORD_0`, one per position; zeros where the file has none.
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
    /// Four joints of `Model::skin` for each position; empty in a mesh that no node skins.
    pub joints: Vec<[u8; 4]>,
    /// How much each of those joints moves the vertex; the four add up to 1.
    pub weights: Vec<[f32; 4]>,
    /// Index into `Model::materials`; `None` is glTF's default material (white).
    pub material: Option<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Material {
    pub name: Option<String>,
    /// Linear RGBA.
    pub base_color: [f32; 4],
    /// Index into `Model::images`.
    pub base_color_texture: Option<usize>,
}

/// An axis-aligned box in model space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub min: Vec3,
    pub max: Vec3,
}

/// Why a model cannot be loaded.
#[derive(Debug)]
pub enum ModelError {
    /// A file cannot be read.
    Read { file: String, reason: String },
    /// The model is larger than a limit of the engine.
    TooLarge { what: &'static str, limit: u64 },
    /// The file is broken: not glTF 2.0, or its parts do not fit together.
    Broken(String),
    /// A part of glTF that the engine does not read.
    Unsupported(String),
    /// A buffer names a place outside the folder of the model.
    OutsideFolder(String),
}

impl fmt::Display for ModelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read { file, reason } => write!(f, "cannot read {file}: {reason}"),
            Self::TooLarge { what, limit } => {
                write!(f, "the model is too large: more than {limit} {what}")
            }
            Self::Broken(why) => write!(f, "broken model: {why}"),
            Self::Unsupported(what) => write!(f, "the model uses {what}, which is not supported"),
            Self::OutsideFolder(uri) => write!(
                f,
                "the model refers to `{uri}`, which is not a file inside its folder"
            ),
        }
    }
}

impl std::error::Error for ModelError {}

fn broken(why: impl Into<String>) -> ModelError {
    ModelError::Broken(why.into())
}

fn too_large(what: &'static str, limit: u64) -> ModelError {
    ModelError::TooLarge { what, limit }
}

/// The entry `index` of `list`, which `what` names in the error.
fn entry<'a, T>(list: &'a [T], index: usize, what: &str) -> Result<&'a T, ModelError> {
    list.get(index)
        .ok_or_else(|| broken(format!("there is no {what} {index}")))
}

/// The warnings of one load.
#[derive(Default)]
struct Warnings(Vec<String>);

impl Warnings {
    fn add(&mut self, text: String) {
        if self.0.len() < MAX_WARNINGS {
            self.0.push(text);
        }
    }
}

/// Loads the model at `path`. Files that it refers to must lie in the folder of `path` or
/// below it. A broken or unsupported texture is a warning, not an error.
pub fn load(path: &Path) -> Result<Model, ModelError> {
    let source = source::open(path)?;
    let root = &source.root;
    if !root.asset.version.starts_with("2.") {
        return Err(ModelError::Unsupported(format!(
            "glTF version {}",
            root.asset.version
        )));
    }
    if let Some(extension) = root.extensions_required.first() {
        return Err(ModelError::Unsupported(format!(
            "the extension {extension}"
        )));
    }
    let mut warnings = Warnings::default();
    if root.skins.len() > 1 {
        return Err(ModelError::Unsupported("more than one skin".into()));
    }
    let Tree {
        mut nodes,
        meshes: file_meshes,
        places,
    } = read_nodes(root)?;
    // A skin that no node of the scene uses moves nothing.
    let skin = match root.skins.first() {
        Some(skin) if nodes.iter().any(|node| node.skinned) => {
            Some(skin::read_skin(&source, skin, &places)?)
        }
        _ => None,
    };
    let joint_count = skin.as_ref().map_or(0, |skin| skin.joints.len());
    let (materials, images) = images::read_materials(&source, &mut warnings)?;
    let skinned: BTreeSet<usize> = nodes
        .iter()
        .filter(|node| node.skinned)
        .filter_map(|node| node.mesh)
        .collect();
    let meshes =
        geometry::read_meshes(&source, &file_meshes, &skinned, joint_count, &mut warnings)?;
    let mut joint_of_place = vec![None; nodes.len()];
    for (joint, &place) in skin.iter().flat_map(|skin| &skin.joints).enumerate() {
        joint_of_place[place] = Some(joint);
    }
    let joint_of: Vec<Option<usize>> = places
        .iter()
        .map(|place| place.and_then(|place| joint_of_place[place]))
        .collect();
    let clips = animation::read_clips(&source, &joint_of, joint_count, &mut warnings)?;
    // From the mesh numbers of the file to those of `meshes`.
    for node in &mut nodes {
        node.mesh = node.mesh.and_then(|mesh| file_meshes.get(&mesh).copied());
    }
    let [bounds, collision_bounds] = bounds(&nodes, &meshes)?;
    Ok(Model {
        nodes,
        meshes,
        materials,
        images,
        skin,
        clips,
        bounds,
        collision_bounds,
        warnings: warnings.0,
    })
}

/// The PNG or JPEG picture in `bytes`, if it has at most `most` texels and no side above
/// the engine's limit.
#[cfg(feature = "editor")]
pub(crate) fn picture(bytes: Vec<u8>, most: u64) -> Result<ImageRgba8, String> {
    images::picture(bytes, most)
}

/// The node tree of the scene.
struct Tree {
    /// Their `mesh` still numbered as in the file.
    nodes: Vec<Node>,
    /// The meshes they use, each with its place in `Model::meshes`.
    meshes: BTreeMap<usize, usize>,
    /// For each node of the file, its index into `nodes`.
    places: Vec<Option<usize>>,
}

fn read_nodes(root: &json::Root) -> Result<Tree, ModelError> {
    if root.nodes.len() > MAX_NODES {
        return Err(too_large("nodes", MAX_NODES as u64));
    }
    let scene = match root.scene {
        Some(index) => Some(entry(&root.scenes, index.value(), "scene")?),
        None => root.scenes.first(),
    };
    let roots: Vec<usize> = match scene {
        Some(scene) => scene.nodes.iter().map(|node| node.value()).collect(),
        // Without a scene: the nodes that are no node's child.
        None => {
            let mut child = vec![false; root.nodes.len()];
            for index in root.nodes.iter().flat_map(|n| n.children.iter().flatten()) {
                if let Some(child) = child.get_mut(index.value()) {
                    *child = true;
                }
            }
            (0..root.nodes.len()).filter(|&i| !child[i]).collect()
        }
    };

    // A walk with its own stack: a deep tree must not overflow the program's. A node is
    // marked when it is put on the stack, so a cycle or a second parent ends the walk.
    let mut seen = vec![false; root.nodes.len()];
    let mut stack = Vec::new();
    let mut put = |stack: &mut Vec<(usize, Option<usize>)>, index: usize, parent| {
        entry(&root.nodes, index, "node")?;
        if std::mem::replace(&mut seen[index], true) {
            return Err(broken(format!(
                "node {index} is in the tree twice (a cycle or two parents)"
            )));
        }
        stack.push((index, parent));
        Ok(())
    };
    for &index in roots.iter().rev() {
        put(&mut stack, index, None)?;
    }
    let mut nodes: Vec<Node> = Vec::new();
    let mut world: Vec<Mat4> = Vec::new();
    let mut meshes = BTreeMap::new();
    let mut places = vec![None; root.nodes.len()];
    while let Some((index, parent)) = stack.pop() {
        let node = entry(&root.nodes, index, "node")?;
        let transform = transform(node, index)?;
        let placed = parent.map_or(transform, |parent: usize| world[parent] * transform);
        if !placed.is_finite() {
            return Err(broken(format!("node {index} is placed out of range")));
        }
        world.push(placed);
        let mesh = node.mesh.map(|mesh| mesh.value());
        if let Some(mesh) = mesh {
            entry(&root.meshes, mesh, "mesh")?;
            meshes.insert(mesh, 0);
        }
        if let Some(skin) = node.skin {
            entry(&root.skins, skin.value(), "skin")?;
        }
        let number = nodes.len();
        places[index] = Some(number);
        nodes.push(Node {
            name: node.name.clone(),
            transform,
            parent,
            mesh,
            skinned: node.skin.is_some() && mesh.is_some(),
        });
        for child in node.children.iter().flatten().rev() {
            put(&mut stack, child.value(), Some(number))?;
        }
    }
    // Without a scene every node belongs to the model; one that no root leads to is in a
    // cycle.
    if scene.is_none() && nodes.len() != root.nodes.len() {
        return Err(broken("the nodes form a cycle"));
    }
    for (place, number) in meshes.values_mut().enumerate() {
        *number = place;
    }
    Ok(Tree {
        nodes,
        meshes,
        places,
    })
}

fn transform(node: &json::Node, index: usize) -> Result<Mat4, ModelError> {
    let bad = || broken(format!("node {index} has a broken transform"));
    let matrix = if let Some(matrix) = node.matrix {
        Mat4::from_cols_array(&matrix)
    } else {
        let rotation = node
            .rotation
            .map_or(Quat::IDENTITY, |q| Quat::from_array(q.0));
        let length = rotation.length_squared();
        if !(length.is_finite() && length > 1e-12) {
            return Err(bad());
        }
        Mat4::from_scale_rotation_translation(
            Vec3::from(node.scale.unwrap_or([1.0; 3])),
            rotation.normalize(),
            Vec3::from(node.translation.unwrap_or([0.0; 3])),
        )
    };
    matrix.is_finite().then_some(matrix).ok_or_else(bad)
}

/// The boxes around the meshes that are drawn and around those that only collide, where
/// their nodes put them. A mesh that several nodes use counts once for each, against the
/// same limits as the stored geometry.
fn bounds(nodes: &[Node], meshes: &[Mesh]) -> Result<[Option<Bounds>; 2], ModelError> {
    let sizes: Vec<(usize, usize)> = meshes
        .iter()
        .map(|mesh| {
            mesh.primitives.iter().fold((0, 0), |(v, t), p| {
                (v + p.positions.len(), t + p.indices.len() / 3)
            })
        })
        .collect();
    let (mut vertices, mut triangles) = (0, 0);
    let mut world: Vec<Mat4> = Vec::with_capacity(nodes.len());
    let mut bounds: [Option<Bounds>; 2] = [None; 2];
    for node in nodes {
        let placed = node
            .parent
            .map_or(node.transform, |parent| world[parent] * node.transform);
        world.push(placed);
        let Some(mesh) = node.mesh else { continue };
        vertices += sizes[mesh].0;
        triangles += sizes[mesh].1;
        if vertices > MAX_VERTICES {
            return Err(too_large(
                "vertices as placed by the nodes",
                MAX_VERTICES as u64,
            ));
        }
        if triangles > MAX_TRIANGLES {
            return Err(too_large(
                "triangles as placed by the nodes",
                MAX_TRIANGLES as u64,
            ));
        }
        let placed = node.mesh_placement(placed);
        let bounds = &mut bounds[usize::from(node.only_collides())];
        for primitive in &meshes[mesh].primitives {
            for &position in &primitive.positions {
                let point = placed.transform_point3(Vec3::from(position));
                if !point.is_finite() {
                    return Err(broken("a vertex is placed out of range"));
                }
                let b = bounds.get_or_insert(Bounds {
                    min: point,
                    max: point,
                });
                b.min = b.min.min(point);
                b.max = b.max.max(point);
            }
        }
    }
    Ok(bounds)
}
