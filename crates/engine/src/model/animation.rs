//! The animation clips of a model: keys of place, turn and size for the joints of its skin.

use glam::{Quat, Vec3};
use gltf::json::accessor::{ComponentType, Type};
use gltf::json::animation::{Interpolation, Property};
use gltf::json::validation::Checked;

use super::geometry::{Elements, count_of, read_floats};
use super::source::Source;
use super::{
    MAX_CLIP_SECONDS, MAX_CLIPS, MAX_KEYS, ModelError, Warnings, broken, entry, too_large,
};

/// One animation of a model.
#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    /// As in the file; `clip N` where it has none.
    pub name: String,
    /// In seconds: the time of the last key.
    pub length: f32,
    /// One for each joint of `Model::skin`, in its order.
    pub joints: Vec<JointTracks>,
}

/// What a clip changes of one joint, relative to its parent. `None`: the joint keeps what
/// its node has.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct JointTracks {
    pub translation: Option<Track<Vec3>>,
    /// Unit quaternions.
    pub rotation: Option<Track<Quat>>,
    pub scale: Option<Track<Vec3>>,
}

/// The keys of one property.
#[derive(Clone, Debug, PartialEq)]
pub struct Track<T> {
    /// `STEP`: a value holds until the next key. Else `LINEAR`.
    pub step: bool,
    /// In seconds, growing, at least one.
    pub times: Vec<f32>,
    /// One for each time.
    pub values: Vec<T>,
}

/// The clips of the file, each with `joint_count` joints. `joint_of` holds, for each node of
/// the file, the joint that it is.
pub(super) fn read_clips(
    source: &Source,
    joint_of: &[Option<usize>],
    joint_count: usize,
    warnings: &mut Warnings,
) -> Result<Vec<Clip>, ModelError> {
    let animations = &source.root.animations;
    if animations.len() > MAX_CLIPS {
        return Err(too_large("clips", MAX_CLIPS as u64));
    }
    let mut keys = 0;
    let mut clips = Vec::with_capacity(animations.len());
    for (number, animation) in animations.iter().enumerate() {
        let name = animation
            .name
            .clone()
            .unwrap_or_else(|| format!("clip {number}"));
        let mut joints = vec![JointTracks::default(); joint_count];
        let mut length: Option<f32> = None;
        let (mut outside, mut cubic, mut morph) = (false, false, false);
        for channel in &animation.channels {
            let sampler = entry(&animation.samplers, channel.sampler.value(), "sampler")?;
            let node = channel.target.node.value();
            entry(joint_of, node, "node")?;
            let Checked::Valid(property) = channel.target.path else {
                return Err(ModelError::Unsupported("an unknown animation path".into()));
            };
            if property == Property::MorphTargetWeights {
                morph = true;
                continue;
            }
            let Some(joint) = joint_of[node] else {
                outside = true;
                continue;
            };
            let step = match sampler.interpolation {
                Checked::Valid(Interpolation::Linear) => false,
                Checked::Valid(Interpolation::Step) => true,
                Checked::Valid(Interpolation::CubicSpline) => {
                    cubic = true;
                    continue;
                }
                Checked::Invalid => {
                    return Err(ModelError::Unsupported("an unknown interpolation".into()));
                }
            };
            let tracks = &mut joints[joint];
            let taken = match property {
                Property::Translation => tracks.translation.is_some(),
                Property::Rotation => tracks.rotation.is_some(),
                _ => tracks.scale.is_some(),
            };
            if taken {
                return Err(broken(format!(
                    "clip `{name}` changes a property of node {node} twice"
                )));
            }
            let (input, output) = (sampler.input.value(), sampler.output.value());
            let times = read_times(source, input, output, &mut keys)?;
            let last = times.last().copied().unwrap_or_default();
            length = Some(length.map_or(last, |length| length.max(last)));
            match property {
                Property::Rotation => {
                    let values = read_rotations(source, output)?;
                    tracks.rotation = Some(Track {
                        step,
                        times,
                        values,
                    });
                }
                _ => {
                    let values = read_floats::<3>(source, output, Type::Vec3, false)?;
                    let track = Some(Track {
                        step,
                        times,
                        values: values.into_iter().map(Vec3::from).collect(),
                    });
                    if property == Property::Translation {
                        tracks.translation = track;
                    } else {
                        tracks.scale = track;
                    }
                }
            }
        }
        for (left_out, what) in [
            (outside, "nodes that are no joints of the skin"),
            (cubic, "CUBICSPLINE keys"),
            (morph, "morph targets"),
        ] {
            if left_out {
                warnings.add(format!("clip `{name}`: what moves {what} is left out"));
            }
        }
        match length {
            Some(length) => clips.push(Clip {
                name,
                length,
                joints,
            }),
            None => warnings.add(format!(
                "clip `{name}` is left out: nothing in it moves a joint"
            )),
        }
    }
    Ok(clips)
}

/// The times of a sampler whose output has one value for each. `keys` counts those of the
/// whole file.
fn read_times(
    source: &Source,
    input: usize,
    output: usize,
    keys: &mut usize,
) -> Result<Vec<f32>, ModelError> {
    // Counted before anything is read: many channels may name the same accessor.
    let count = count_of(source, input)?;
    *keys = keys.saturating_add(count);
    if *keys > MAX_KEYS {
        return Err(too_large("keys of animations", MAX_KEYS as u64));
    }
    if count_of(source, output)? != count {
        return Err(broken("the times and values of a clip differ in number"));
    }
    let times = read_floats::<1>(source, input, Type::Scalar, false)?;
    let times: Vec<f32> = times.into_iter().map(|[time]| time).collect();
    if times.first().is_some_and(|&first| first < 0.0) || times.windows(2).any(|w| w[1] <= w[0]) {
        return Err(broken("the key times of a clip do not grow"));
    }
    if times.last().is_some_and(|&last| last > MAX_CLIP_SECONDS) {
        return Err(too_large("seconds in a clip", MAX_CLIP_SECONDS as u64));
    }
    Ok(times)
}

/// Turns as floats or as the normalized integers that glTF allows, brought to unit length.
fn read_rotations(source: &Source, index: usize) -> Result<Vec<Quat>, ModelError> {
    let elements = Elements::open(source, index, Type::Vec4)?;
    let value: fn(&[u8], usize) -> f32 = match (elements.component, elements.normalized) {
        (ComponentType::F32, _) => {
            |b, i| f32::from_le_bytes([b[4 * i], b[4 * i + 1], b[4 * i + 2], b[4 * i + 3]])
        }
        (ComponentType::I8, true) => |b, i| (f32::from(b[i] as i8) / 127.0).max(-1.0),
        (ComponentType::U8, true) => |b, i| f32::from(b[i]) / 255.0,
        (ComponentType::I16, true) => {
            |b, i| (f32::from(i16::from_le_bytes([b[2 * i], b[2 * i + 1]])) / 32_767.0).max(-1.0)
        }
        (ComponentType::U16, true) => {
            |b, i| f32::from(u16::from_le_bytes([b[2 * i], b[2 * i + 1]])) / 65_535.0
        }
        _ => {
            return Err(ModelError::Unsupported(format!(
                "the component type of accessor {index}"
            )));
        }
    };
    elements
        .iter()
        .map(|element| {
            let turn = Quat::from_array(std::array::from_fn(|i| value(element, i)));
            let length = turn.length_squared();
            // Not finite values give a length that is not finite either.
            if length.is_finite() && length > 1e-12 {
                Ok(turn.normalize())
            } else {
                Err(broken(format!("accessor {index} has a broken rotation")))
            }
        })
        .collect()
}
