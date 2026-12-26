//! The skin of a model and, for each vertex of a skinned mesh, the joints that move it.

use glam::Mat4;
use gltf::json;
use gltf::json::accessor::{ComponentType, Type};
use gltf::json::mesh::Semantic;
use gltf::json::validation::Checked;

use super::geometry::{Elements, count_of, read_floats};
use super::source::Source;
use super::{MAX_JOINTS, ModelError, Warnings, broken, entry, too_large};

/// The bones that move the skinned meshes of a model.
#[derive(Clone, Debug, PartialEq)]
pub struct Skin {
    /// Indices into `Model::nodes`. A joint number of a vertex or a clip is a place in
    /// this list.
    pub joints: Vec<usize>,
    /// One for each joint: from the frame of the mesh to that of the joint.
    pub inverse_bind: Vec<Mat4>,
}

/// The skin of the file. `places` holds, for each node of the file, its index into
/// `Model::nodes`.
pub(super) fn read_skin(
    source: &Source,
    skin: &json::Skin,
    places: &[Option<usize>],
) -> Result<Skin, ModelError> {
    let count = skin.joints.len();
    if count == 0 {
        return Err(broken("a skin has no joints"));
    }
    if count > MAX_JOINTS {
        return Err(too_large("joints", MAX_JOINTS as u64));
    }
    let mut joints = Vec::with_capacity(count);
    for joint in &skin.joints {
        let number = joint.value();
        let place = *entry(places, number, "node")?;
        let place =
            place.ok_or_else(|| broken(format!("joint node {number} is not in the scene")))?;
        if joints.contains(&place) {
            return Err(broken(format!("node {number} is a joint twice")));
        }
        joints.push(place);
    }
    let inverse_bind = match skin.inverse_bind_matrices {
        Some(index) => {
            // glTF allows more matrices than joints.
            let stored = count_of(source, index.value())?;
            if stored < count || stored > MAX_JOINTS {
                return Err(broken(
                    "the inverse bind matrices do not fit the joints in number",
                ));
            }
            let matrices = read_floats::<16>(source, index.value(), Type::Mat4, false)?;
            matrices[..count]
                .iter()
                .map(Mat4::from_cols_array)
                .collect()
        }
        None => vec![Mat4::IDENTITY; count],
    };
    Ok(Skin {
        joints,
        inverse_bind,
    })
}

/// For each vertex, four joints and how much each of them moves it.
type Influences = (Vec<[u8; 4]>, Vec<[f32; 4]>);

/// The joints and weights of the `vertices` vertices of a primitive of a skinned mesh, the
/// weights of each vertex brought to a sum of 1.
pub(super) fn read_influences(
    source: &Source,
    primitive: &json::mesh::Primitive,
    vertices: usize,
    joint_count: usize,
    place: &str,
    warnings: &mut Warnings,
) -> Result<Influences, ModelError> {
    let attribute = |semantic| {
        primitive
            .attributes
            .get(&Checked::Valid(semantic))
            .map(|index| index.value())
    };
    let (Some(joints), Some(weights)) = (
        attribute(Semantic::Joints(0)),
        attribute(Semantic::Weights(0)),
    ) else {
        return Err(broken(format!(
            "{place} is skinned but has no joints and weights"
        )));
    };
    if attribute(Semantic::Joints(1)).is_some() || attribute(Semantic::Weights(1)).is_some() {
        warnings.add(format!(
            "{place}: a vertex can follow 4 joints, the others are left out"
        ));
    }
    // Before reading, so that a long accessor cannot be read again for every primitive.
    if count_of(source, joints)? != vertices || count_of(source, weights)? != vertices {
        return Err(broken("the attributes of a primitive differ in length"));
    }
    let joints = read_joints(source, joints, joint_count)?;
    let mut weights = read_floats::<4>(source, weights, Type::Vec4, true)?;
    for vertex in &mut weights {
        // In f64, so that large weights do not overflow.
        let sum: f64 = vertex.iter().map(|&w| f64::from(w)).sum();
        if vertex.iter().any(|&w| w < 0.0) || sum <= 0.0 {
            return Err(broken("a vertex has a negative weight or none at all"));
        }
        *vertex = vertex.map(|w| (f64::from(w) / sum) as f32);
    }
    Ok((joints, weights))
}

/// Four joint numbers per vertex, each below `joint_count`, which is at most `MAX_JOINTS`.
fn read_joints(
    source: &Source,
    index: usize,
    joint_count: usize,
) -> Result<Vec<[u8; 4]>, ModelError> {
    let elements = Elements::open(source, index, Type::Vec4)?;
    let value: fn(&[u8], usize) -> u16 = match elements.component {
        ComponentType::U8 => |b, i| u16::from(b[i]),
        ComponentType::U16 => |b, i| u16::from_le_bytes([b[2 * i], b[2 * i + 1]]),
        _ => {
            return Err(ModelError::Unsupported(format!(
                "the component type of accessor {index}"
            )));
        }
    };
    let mut out = Vec::with_capacity(elements.count);
    for element in elements.iter() {
        let mut vertex = [0; 4];
        for (i, joint) in vertex.iter_mut().enumerate() {
            let number = value(element, i);
            *joint = u8::try_from(number)
                .ok()
                .filter(|&j| usize::from(j) < joint_count)
                .ok_or_else(|| broken(format!("there is no joint {number}")))?;
        }
        out.push(vertex);
    }
    Ok(out)
}
