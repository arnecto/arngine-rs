//! Meshes: accessors read with their ranges checked, and triangle lists made of them.

use std::collections::{BTreeMap, BTreeSet};

use glam::{DVec3, Vec3};
use gltf::json;
use gltf::json::accessor::{ComponentType, Type};
use gltf::json::mesh::{Mode, Semantic};
use gltf::json::validation::Checked;

use super::skin::read_influences;
use super::source::Source;
use super::{
    MAX_TRIANGLES, MAX_VERTICES, Mesh, ModelError, Primitive, Warnings, broken, entry, too_large,
};

/// How much of the limits is used.
#[derive(Default)]
struct Used {
    vertices: usize,
    triangles: usize,
}

/// The meshes of `wanted` (file number to place), in the order of the file. Those in
/// `skinned` have joints and weights, for a skin of `joint_count` joints.
pub(super) fn read_meshes(
    source: &Source,
    wanted: &BTreeMap<usize, usize>,
    skinned: &BTreeSet<usize>,
    joint_count: usize,
    warnings: &mut Warnings,
) -> Result<Vec<Mesh>, ModelError> {
    let mut used = Used::default();
    let mut meshes = Vec::with_capacity(wanted.len());
    for &number in wanted.keys() {
        let mesh = entry(&source.root.meshes, number, "mesh")?;
        let mut primitives = Vec::new();
        for (index, primitive) in mesh.primitives.iter().enumerate() {
            let place = format!("mesh {number}, primitive {index}");
            let mut read = match read_primitive(source, primitive, &mut used)? {
                Ok(read) => read,
                Err(why) => {
                    warnings.add(format!("{place} is left out: {why}"));
                    continue;
                }
            };
            if primitive.targets.as_ref().is_some_and(|t| !t.is_empty()) {
                warnings.add(format!("{place}: its morph targets are left out"));
            }
            if skinned.contains(&number) {
                let vertices = read.positions.len();
                (read.joints, read.weights) =
                    read_influences(source, primitive, vertices, joint_count, &place, warnings)?;
            }
            primitives.push(read);
        }
        meshes.push(Mesh {
            name: mesh.name.clone(),
            primitives,
        });
    }
    Ok(meshes)
}

/// The primitive as a triangle list, or why it is left out.
fn read_primitive(
    source: &Source,
    primitive: &json::mesh::Primitive,
    used: &mut Used,
) -> Result<Result<Primitive, &'static str>, ModelError> {
    let mode = match primitive.mode {
        Checked::Valid(mode @ (Mode::Triangles | Mode::TriangleStrip | Mode::TriangleFan)) => mode,
        Checked::Valid(Mode::Points) => return Ok(Err("it draws points")),
        Checked::Valid(_) => return Ok(Err("it draws lines")),
        Checked::Invalid => return Err(ModelError::Unsupported("an unknown draw mode".into())),
    };
    let attribute = |semantic| {
        primitive
            .attributes
            .get(&Checked::Valid(semantic))
            .map(|index| index.value())
    };
    let Some(positions) = attribute(Semantic::Positions) else {
        return Ok(Err("it has no positions"));
    };

    // Counted before anything is read, so that no file makes much work of little data.
    let count = count_of(source, positions)?;
    used.vertices = used.vertices.saturating_add(count);
    if used.vertices > MAX_VERTICES {
        return Err(too_large("vertices", MAX_VERTICES as u64));
    }
    let index_count = match primitive.indices {
        Some(index) => count_of(source, index.value())?,
        None => count,
    };
    let triangles = match mode {
        Mode::Triangles => index_count / 3,
        _ => index_count.saturating_sub(2),
    };
    used.triangles = used.triangles.saturating_add(triangles);
    if used.triangles > MAX_TRIANGLES {
        return Err(too_large("triangles", MAX_TRIANGLES as u64));
    }

    let positions = read_floats::<3>(source, positions, Type::Vec3, false)?;
    let indices = match primitive.indices {
        Some(index) => read_indices(source, index.value(), positions.len())?,
        None => (0..positions.len() as u32).collect(),
    };
    let indices = match mode {
        Mode::Triangles if !indices.len().is_multiple_of(3) => {
            return Err(broken("an index count is not a multiple of 3"));
        }
        Mode::Triangles => indices,
        _ => unroll(&indices, mode == Mode::TriangleFan),
    };
    if indices.is_empty() {
        return Ok(Err("it has no triangle"));
    }
    // Before reading, so that a long accessor cannot be read again for every primitive.
    for index in [Semantic::Normals, Semantic::TexCoords(0)]
        .into_iter()
        .filter_map(attribute)
    {
        if count_of(source, index)? != positions.len() {
            return Err(broken("the attributes of a primitive differ in length"));
        }
    }
    let normals = match attribute(Semantic::Normals) {
        Some(index) => read_floats::<3>(source, index, Type::Vec3, false)?,
        None => make_normals(&positions, &indices),
    };
    let uvs = match attribute(Semantic::TexCoords(0)) {
        Some(index) => read_floats::<2>(source, index, Type::Vec2, true)?,
        None => vec![[0.0; 2]; positions.len()],
    };
    let material = primitive.material.map(|material| material.value());
    if let Some(material) = material {
        entry(&source.root.materials, material, "material")?;
    }
    Ok(Ok(Primitive {
        positions,
        normals,
        uvs,
        indices,
        joints: Vec::new(),
        weights: Vec::new(),
        material,
    }))
}

pub(super) fn count_of(source: &Source, index: usize) -> Result<usize, ModelError> {
    let accessor = entry(&source.root.accessors, index, "accessor")?;
    usize::try_from(accessor.count.0).map_err(|_| too_large("vertices", MAX_VERTICES as u64))
}

/// The elements of an accessor, all of them inside its buffer view.
pub(super) struct Elements<'a> {
    data: &'a [u8],
    offset: usize,
    stride: usize,
    size: usize,
    pub(super) count: usize,
    pub(super) component: ComponentType,
    pub(super) normalized: bool,
}

impl<'a> Elements<'a> {
    pub(super) fn open(source: &'a Source, index: usize, shape: Type) -> Result<Self, ModelError> {
        let accessor = entry(&source.root.accessors, index, "accessor")?;
        if accessor.sparse.is_some() {
            return Err(ModelError::Unsupported("a sparse accessor".into()));
        }
        let (Checked::Valid(found), Checked::Valid(component)) =
            (accessor.type_, accessor.component_type)
        else {
            return Err(ModelError::Unsupported("an unknown accessor type".into()));
        };
        if found != shape {
            return Err(broken(format!("accessor {index} has the wrong type")));
        }
        let component = component.0;
        let size = component.size() * shape.multiplicity();
        let view = accessor
            .buffer_view
            .ok_or_else(|| broken(format!("accessor {index} has no data")))?
            .value();
        let data = source.view(view)?;
        let stride = entry(&source.root.buffer_views, view, "buffer view")?
            .byte_stride
            .map_or(0, |stride| stride.0);
        let stride = if stride == 0 { size } else { stride };
        let offset = accessor.byte_offset.map_or(0, |offset| offset.0);
        let count = count_of(source, index)?;
        let offset = usize::try_from(offset).unwrap_or(usize::MAX);
        let end = count
            .checked_sub(1)
            .and_then(|n| n.checked_mul(stride))
            .and_then(|n| n.checked_add(offset))
            .and_then(|n| n.checked_add(size));
        if stride < size || end.is_none_or(|end| end > data.len()) {
            return Err(broken(format!(
                "accessor {index} is empty or reaches past its data"
            )));
        }
        Ok(Self {
            data,
            offset,
            stride,
            size,
            count,
            component,
            normalized: accessor.normalized,
        })
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = &'a [u8]> {
        let (data, offset, stride, size) = (self.data, self.offset, self.stride, self.size);
        (0..self.count).map(move |i| &data[offset + i * stride..][..size])
    }
}

/// Finite floats, `N` per element. `integers` also allows the normalized unsigned types
/// that glTF allows for texture coordinates.
pub(super) fn read_floats<const N: usize>(
    source: &Source,
    index: usize,
    shape: Type,
    integers: bool,
) -> Result<Vec<[f32; N]>, ModelError> {
    let elements = Elements::open(source, index, shape)?;
    let value: fn(&[u8]) -> f32 = match (elements.component, elements.normalized) {
        (ComponentType::F32, _) => |b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
        (ComponentType::U8, true) if integers => |b| f32::from(b[0]) / 255.0,
        (ComponentType::U16, true) if integers => {
            |b| f32::from(u16::from_le_bytes([b[0], b[1]])) / 65_535.0
        }
        _ => {
            return Err(ModelError::Unsupported(format!(
                "the component type of accessor {index}"
            )));
        }
    };
    let size = elements.component.size();
    let mut out = Vec::with_capacity(elements.count);
    for element in elements.iter() {
        let values: [f32; N] = std::array::from_fn(|i| value(&element[i * size..]));
        if !values.iter().all(|v| v.is_finite()) {
            return Err(broken(format!(
                "accessor {index} has a value that is not finite"
            )));
        }
        out.push(values);
    }
    Ok(out)
}

/// Indices below `vertices`.
fn read_indices(source: &Source, index: usize, vertices: usize) -> Result<Vec<u32>, ModelError> {
    let elements = Elements::open(source, index, Type::Scalar)?;
    let value: fn(&[u8]) -> u32 = match elements.component {
        ComponentType::U8 => |b| u32::from(b[0]),
        ComponentType::U16 => |b| u32::from(u16::from_le_bytes([b[0], b[1]])),
        ComponentType::U32 => |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
        _ => {
            return Err(ModelError::Unsupported(format!(
                "the component type of accessor {index}"
            )));
        }
    };
    let indices: Vec<u32> = elements.iter().map(value).collect();
    if indices.iter().any(|&i| i as usize >= vertices) {
        return Err(broken("an index is out of range"));
    }
    Ok(indices)
}

/// A strip or fan as a list, with the winding of the glTF specification. Triangles that
/// name a vertex twice, which join strips, are dropped.
fn unroll(indices: &[u32], fan: bool) -> Vec<u32> {
    let mut list = Vec::new();
    for i in 0..indices.len().saturating_sub(2) {
        let [a, b, c] = if fan {
            [indices[i + 1], indices[i + 2], indices[0]]
        } else {
            [indices[i], indices[i + 1 + i % 2], indices[i + 2 - i % 2]]
        };
        if a != b && b != c && c != a {
            list.extend_from_slice(&[a, b, c]);
        }
    }
    list
}

/// Area-weighted vertex normals; +y for a vertex of no triangle with an area.
fn make_normals(positions: &[[f32; 3]], indices: &[u32]) -> Vec<[f32; 3]> {
    // In f64, so that large coordinates do not overflow.
    let mut sums = vec![DVec3::ZERO; positions.len()];
    for triangle in indices.as_chunks::<3>().0 {
        let [a, b, c] = [0, 1, 2].map(|k| Vec3::from(positions[triangle[k] as usize]).as_dvec3());
        let normal = (b - a).cross(c - a);
        for &i in triangle {
            sums[i as usize] += normal;
        }
    }
    sums.iter()
        .map(|sum| sum.try_normalize().unwrap_or(DVec3::Y).as_vec3().to_array())
        .collect()
}
