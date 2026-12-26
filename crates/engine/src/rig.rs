//! The bones of a model that was read, and where a clip has them at a time: the matrices
//! that the renderer bends the skinned meshes with (`render/skinning.rs`). Numbers in,
//! numbers out: the same clip and time give the same pose, whoever asks. No GPU types.

use glam::{Mat4, Quat, Vec3};

use crate::model::{Clip, JointTracks, Model, Track};

/// Rows of a joint in the output of `Rig::pose`: the fourth of the matrix is always
/// (0, 0, 0, 1).
pub(crate) const ROWS_PER_JOINT: usize = 3;

/// What a skinned model shows: a clip of its file and the time in it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ShownPose {
    /// See `Rig::clip`.
    pub(crate) clip: usize,
    /// In seconds. Before the first key of a bone it is as at that key, after the last as
    /// at that one.
    pub(crate) time: f32,
}

/// See the module's description.
#[derive(Debug)]
pub(crate) struct Rig {
    /// The joints and the nodes above them, a parent before its children.
    bones: Vec<Bone>,
    /// One for each joint.
    inverse_bind: Vec<Mat4>,
    clips: Vec<Clip>,
}

#[derive(Debug)]
struct Bone {
    /// Index into `Rig::bones`.
    parent: Option<usize>,
    /// The joint that it is.
    joint: Option<usize>,
    /// Relative to the parent, as the node of the file has it.
    rest: Mat4,
    /// `rest` in parts, for what a clip leaves as it is.
    parts: Parts,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Parts {
    scale: Vec3,
    rotation: Quat,
    translation: Vec3,
}

impl Parts {
    fn of(rest: Mat4) -> Self {
        let (scale, rotation, translation) = rest.to_scale_rotation_translation();
        Self {
            scale,
            // A bone without size along an axis has no rotation that could be read.
            rotation: if rotation.is_finite() {
                rotation
            } else {
                Quat::IDENTITY
            },
            translation,
        }
    }
}

impl Rig {
    /// Takes the skin and the clips out of `model`; `None` if it has no skin.
    pub(crate) fn take(model: &mut Model) -> Option<Self> {
        let skin = model.skin.take()?;
        let nodes = &model.nodes;
        let mut joint_of = vec![None; nodes.len()];
        let mut needed = vec![false; nodes.len()];
        for (joint, &node) in skin.joints.iter().enumerate() {
            joint_of[node] = Some(joint);
            let mut above = Some(node);
            while let Some(node) = above.filter(|&node| !needed[node]) {
                needed[node] = true;
                above = nodes[node].parent;
            }
        }
        let mut bone_of = vec![None; nodes.len()];
        let mut bones = Vec::new();
        for (index, node) in nodes.iter().enumerate().filter(|&(index, _)| needed[index]) {
            bone_of[index] = Some(bones.len());
            bones.push(Bone {
                parent: node.parent.and_then(|parent| bone_of[parent]),
                joint: joint_of[index],
                rest: node.transform,
                parts: Parts::of(node.transform),
            });
        }
        Some(Self {
            bones,
            inverse_bind: skin.inverse_bind,
            clips: std::mem::take(&mut model.clips),
        })
    }

    pub(crate) fn joints(&self) -> usize {
        self.inverse_bind.len()
    }

    /// The clip called `name`, for `ShownPose`.
    pub(crate) fn clip(&self, name: &str) -> Option<usize> {
        self.clips.iter().position(|clip| clip.name == name)
    }

    pub(crate) fn clip_names(&self) -> impl Iterator<Item = &str> {
        self.clips.iter().map(|clip| clip.name.as_str())
    }

    /// Adds the matrices of a pose to `rows`: `ROWS_PER_JOINT` rows for each joint, from
    /// where a vertex was modelled to where the bone carries it, both in the frame of the
    /// model. Without `shown` the bones are as the nodes of the file. `placed` is only room
    /// to work in. Nothing is allocated once both are large enough.
    pub(crate) fn pose(
        &self,
        shown: Option<ShownPose>,
        placed: &mut Vec<Mat4>,
        rows: &mut Vec<[f32; 4]>,
    ) {
        let clip = shown.and_then(|shown| Some((self.clips.get(shown.clip)?, shown.time)));
        let first = rows.len();
        rows.resize(first + ROWS_PER_JOINT * self.joints(), [0.0; 4]);
        placed.clear();
        for bone in &self.bones {
            let local = match (clip, bone.joint) {
                (Some((clip, time)), Some(joint)) => bone.local(&clip.joints[joint], time),
                _ => bone.rest,
            };
            let world = bone.parent.map_or(local, |parent| placed[parent] * local);
            placed.push(world);
            if let Some(joint) = bone.joint {
                let matrix = world * self.inverse_bind[joint];
                let at = first + ROWS_PER_JOINT * joint;
                for (index, row) in rows[at..at + ROWS_PER_JOINT].iter_mut().enumerate() {
                    *row = matrix.row(index).to_array();
                }
            }
        }
    }
}

impl Bone {
    /// Relative to the parent at `time` of a clip that moves it by `tracks`.
    fn local(&self, tracks: &JointTracks, time: f32) -> Mat4 {
        let JointTracks {
            translation,
            rotation,
            scale,
        } = tracks;
        if translation.is_none() && rotation.is_none() && scale.is_none() {
            return self.rest;
        }
        let rest = self.parts;
        Mat4::from_scale_rotation_translation(
            sampled(scale.as_ref(), time, Vec3::lerp).unwrap_or(rest.scale),
            // The shorter way round and normalized. Keys are close, so no `slerp`.
            sampled(rotation.as_ref(), time, Quat::lerp).unwrap_or(rest.rotation),
            sampled(translation.as_ref(), time, Vec3::lerp).unwrap_or(rest.translation),
        )
    }
}

/// The value of a track at `time`; `None` without a track.
fn sampled<T: Copy>(
    track: Option<&Track<T>>,
    time: f32,
    mix: impl Fn(T, T, f32) -> T,
) -> Option<T> {
    let track = track?;
    let next = track.times.partition_point(|&key| key <= time);
    let Some(last) = next.checked_sub(1) else {
        return track.values.first().copied();
    };
    let value = *track.values.get(last)?;
    match (track.values.get(next), track.times.get(next)) {
        (Some(&after), Some(&end)) if !track.step => {
            let start = track.times[last];
            Some(mix(value, after, (time - start) / (end - start)))
        }
        _ => Some(value),
    }
}

/// What moves a vertex, in the eight bytes that the renderer takes: four joints, then how
/// much each moves it, in parts of 255 that add up to 255. If rounding left some out, the
/// vertex would shrink towards the origin.
pub(crate) fn influence(joints: [u8; 4], weights: [f32; 4]) -> [u8; 8] {
    let mut parts = weights.map(|weight| (weight * 255.0).round() as u8);
    let sum: i32 = parts.iter().map(|&part| i32::from(part)).sum();
    // At most two are missing or too many, and the heaviest has at least 64.
    if let Some(heaviest) = parts.iter_mut().max() {
        *heaviest = (i32::from(*heaviest) + 255 - sum).clamp(0, 255) as u8;
    }
    let ([a, b, c, d], [e, f, g, h]) = (joints, parts);
    [a, b, c, d, e, f, g, h]
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::model::{Node, Skin, load};

    fn node(parent: Option<usize>, transform: Mat4) -> Node {
        Node {
            name: None,
            transform,
            parent,
            mesh: None,
            skinned: false,
        }
    }

    fn track<T>(step: bool, times: &[f32], values: Vec<T>) -> Option<Track<T>> {
        Some(Track {
            step,
            times: times.to_vec(),
            values,
        })
    }

    /// A node that no bone needs; then an armature at x = 10 with a hip 1 m up and an arm
    /// 1 m above that. The arm is joint 0. The clip moves the hip 2 m along z in the second
    /// from 1 to 2 and turns the arm a quarter about z.
    fn model() -> Model {
        let up = Mat4::from_translation(Vec3::Y);
        let armature = Mat4::from_translation(Vec3::X * 10.0);
        let quarter = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
        let hip = JointTracks {
            translation: track(false, &[1.0, 2.0], vec![Vec3::Y, Vec3::new(0.0, 1.0, 2.0)]),
            ..JointTracks::default()
        };
        let arm = JointTracks {
            // The same turn as `quarter`, written the other way round.
            rotation: track(false, &[0.0, 2.0], vec![Quat::IDENTITY, -quarter]),
            scale: track(true, &[0.0, 1.5], vec![Vec3::ONE, Vec3::splat(2.0)]),
            ..JointTracks::default()
        };
        Model {
            nodes: vec![
                node(None, Mat4::from_translation(Vec3::splat(5.0))),
                node(None, armature),
                node(Some(1), up),
                node(Some(2), up),
            ],
            meshes: Vec::new(),
            materials: Vec::new(),
            images: Vec::new(),
            skin: Some(Skin {
                joints: vec![3, 2],
                inverse_bind: vec![(armature * up * up).inverse(), (armature * up).inverse()],
            }),
            clips: vec![Clip {
                name: "wave".to_string(),
                length: 2.0,
                joints: vec![arm, hip],
            }],
            bounds: None,
            collision_bounds: None,
            warnings: Vec::new(),
        }
    }

    fn rows(rig: &Rig, shown: Option<ShownPose>) -> Vec<[f32; 4]> {
        let (mut placed, mut rows) = (Vec::new(), Vec::new());
        rig.pose(shown, &mut placed, &mut rows);
        rows
    }

    /// Where the joint `joint` carries `point`, as the shader reckons.
    fn carried(rows: &[[f32; 4]], joint: usize, point: Vec3) -> Vec3 {
        let at = |row: usize| {
            let [x, y, z, w] = rows[ROWS_PER_JOINT * joint + row];
            Vec3::new(x, y, z).dot(point) + w
        };
        Vec3::new(at(0), at(1), at(2))
    }

    fn close(a: Vec3, b: Vec3) {
        assert!(a.distance(b) < 1e-5, "{a} is not {b}");
    }

    #[test]
    fn without_a_clip_a_vertex_stays_where_it_was_modelled() {
        let mut model = model();
        let rig = Rig::take(&mut model).expect("a skin");
        assert!(model.skin.is_none() && model.clips.is_empty());
        assert_eq!((rig.joints(), rig.bones.len()), (2, 3));
        let rows = rows(&rig, None);
        assert_eq!(rows.len(), 2 * ROWS_PER_JOINT);
        for joint in 0..2 {
            let point = Vec3::new(10.5, 2.5, -0.5);
            close(carried(&rows, joint, point), point);
        }
        // A clip that there is not is no clip.
        let shown = ShownPose { clip: 7, time: 1.0 };
        let (mut placed, mut other) = (Vec::new(), Vec::new());
        rig.pose(Some(shown), &mut placed, &mut other);
        assert_eq!(other, rows);
        assert!(Rig::take(&mut model).is_none());
    }

    #[test]
    fn bones_carry_what_hangs_on_them_between_and_beyond_the_keys() {
        let rig = Rig::take(&mut model()).expect("a skin");
        let clip = rig.clip("wave").expect("it is there");
        assert_eq!(rig.clip("run"), None);
        assert_eq!(rig.clip_names().collect::<Vec<_>>(), ["wave"]);
        let at = |time| rows(&rig, Some(ShownPose { clip, time }));
        // The joint of the arm, and a point 1 m above it.
        let (arm, above) = (Vec3::new(10.0, 2.0, 0.0), Vec3::new(10.0, 3.0, 0.0));
        let start = at(0.0);
        close(carried(&start, 1, arm), arm);
        close(carried(&start, 0, above), above);
        // Half way of the hip; the arm has made three quarters of its turn, by keys far
        // apart, and has just become twice as long.
        let middle = at(1.5);
        let moved = arm + Vec3::Z;
        close(carried(&middle, 1, arm), moved);
        close(carried(&middle, 0, arm), moved);
        let reach = carried(&middle, 0, above) - moved;
        assert!((reach.length() - 2.0).abs() < 1e-5 && reach.x < -1.0 && reach.y > 0.0);
        // At the end: turned to -x. After it the same.
        let end = at(2.0);
        close(carried(&end, 0, above), Vec3::new(8.0, 2.0, 2.0));
        assert_eq!(at(60.0), end);
        assert_eq!(at(-1.0), start);
        assert_eq!(at(f32::NAN), start);
    }

    #[test]
    fn a_step_holds_until_the_next_key() {
        let track = Track {
            step: true,
            times: vec![1.0, 2.0],
            values: vec![3.0, 5.0],
        };
        let at = |time| sampled(Some(&track), time, |a: f32, b, s| a + (b - a) * s);
        let values = [0.0, 1.0, 1.99, 2.0, 9.0].map(at);
        assert_eq!(values, [3.0, 3.0, 3.0, 5.0, 5.0].map(Some));
        assert_eq!(sampled(None, 1.0, |a: f32, _, _| a), None);
    }

    #[test]
    fn a_bone_without_size_gives_numbers() {
        let mut model = model();
        model.nodes[3].transform = Mat4::from_scale(Vec3::ZERO);
        let rig = Rig::take(&mut model).expect("a skin");
        let rows = rows(&rig, Some(ShownPose { clip: 0, time: 1.0 }));
        assert!(rows.iter().flatten().all(|value| value.is_finite()));
    }

    #[test]
    fn poses_follow_one_another_and_the_room_is_used_again() {
        let rig = Rig::take(&mut model()).expect("a skin");
        let shown = Some(ShownPose { clip: 0, time: 1.2 });
        let (mut placed, mut both) = (Vec::new(), Vec::new());
        rig.pose(None, &mut placed, &mut both);
        rig.pose(shown, &mut placed, &mut both);
        let half = ROWS_PER_JOINT * rig.joints();
        assert_eq!(both[..half], rows(&rig, None));
        assert_eq!(both[half..], rows(&rig, shown));
        let room = (placed.capacity(), both.capacity());
        both.clear();
        rig.pose(shown, &mut placed, &mut both);
        rig.pose(None, &mut placed, &mut both);
        assert_eq!((placed.capacity(), both.capacity()), room);
    }

    #[test]
    fn weights_become_bytes_that_add_up() {
        let third = 1.0 / 3.0;
        for weights in [
            [1.0, 0.0, 0.0, 0.0],
            [0.25; 4],
            [third, third, third, 0.0],
            [0.5, 0.498, 0.001, 0.001],
            [0.0, 0.002, 0.498, 0.5],
        ] {
            let [a, b, c, d, parts @ ..] = influence([4, 3, 2, 1], weights);
            assert_eq!([a, b, c, d], [4, 3, 2, 1]);
            assert_eq!(parts.iter().map(|&p| u32::from(p)).sum::<u32>(), 255);
            for (part, weight) in parts.into_iter().zip(weights) {
                assert!(
                    (f32::from(part) / 255.0 - weight).abs() < 0.01,
                    "{weights:?}"
                );
            }
        }
    }

    /// The vertices of a shipped character as the shader bends them.
    struct Character {
        model: Model,
        rig: Rig,
    }

    impl Character {
        fn read(file: &str) -> Self {
            let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/models");
            let mut model = load(&folder.join(file)).expect("it loads");
            let rig = Rig::take(&mut model).expect("a skin");
            Self { model, rig }
        }

        /// Each vertex as modelled and as bent.
        fn bent(&self, clip: Option<(&str, f32)>) -> Vec<(Vec3, Vec3)> {
            let shown = clip.map(|(name, time)| ShownPose {
                clip: self.rig.clip(name).expect("it is there"),
                time,
            });
            let rows = rows(&self.rig, shown);
            let primitives = self.model.meshes.iter().flat_map(|mesh| &mesh.primitives);
            let vertices =
                primitives.flat_map(|p| p.positions.iter().zip(&p.joints).zip(&p.weights));
            vertices
                .map(|((&position, &joints), &weights)| {
                    let position = Vec3::from(position);
                    let bytes = influence(joints, weights);
                    let moved = (0..4).map(|i| {
                        let share = f32::from(bytes[4 + i]) / 255.0;
                        carried(&rows, usize::from(bytes[i]), position) * share
                    });
                    (position, moved.sum())
                })
                .collect()
        }
    }

    /// Minimum and maximum corner.
    fn bounds(vertices: &[(Vec3, Vec3)]) -> [Vec3; 2] {
        let start = [Vec3::INFINITY, Vec3::NEG_INFINITY];
        vertices.iter().fold(start, |[low, high], &(_, bent)| {
            [low.min(bent), high.max(bent)]
        })
    }

    #[test]
    fn the_shipped_characters_stand_run_and_fall() {
        for file in ["soldier_rigged.glb", "raider_rigged.glb"] {
            let character = Character::read(file);
            for (modelled, bent) in character.bent(None) {
                assert!(modelled.distance(bent) < 1e-4, "{file}: {modelled} {bent}");
            }
            // One foot is on the ground in the middle of a step, and the head stays up.
            for time in [0.0, 0.2, 0.4] {
                let [low, high] = bounds(&character.bent(Some(("run", time))));
                assert!((-0.05..0.12).contains(&low.y), "{file} {time}: {low}");
                assert!((1.5..1.95).contains(&high.y), "{file} {time}: {high}");
            }
            // Lying: long and low, and on the ground.
            let [low, high] = bounds(&character.bent(Some(("death", 100.0))));
            assert!(low.y.abs() < 0.05 && high.y < 0.8, "{file}: {low} {high}");
            let size = high - low;
            assert!(size.x.max(size.z) > 1.4, "{file}: {size}");
        }
    }
}
