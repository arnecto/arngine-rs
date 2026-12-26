//! Skins, joints, weights and clips.

use std::path::PathBuf;

use glam::{Mat4, Quat, Vec3};

use super::tests::{Folder, shipped};
use super::*;

/// A skinned triangle: a mesh node, and a hip with an arm as its joints. One clip moves
/// the hip and turns the arm.
const SKINNED: &str = r#"{
"asset": {"version": "2.0"},
"scene": 0,
"scenes": [{"nodes": [0, 1]}],
"nodes": [{"name": "body", "mesh": 0, "skin": 0},
          {"name": "hip", "children": [2]},
          {"name": "arm"}],
"skins": [{"joints": [1, 2], "inverseBindMatrices": 4}],
"meshes": [{"primitives": [{"attributes": {"POSITION": 0, "JOINTS_0": 2, "WEIGHTS_0": 3},
                            "indices": 1}]}],
"animations": [{"name": "wave",
    "channels": [{"sampler": 0, "target": {"node": 1, "path": "translation"}},
                 {"sampler": 1, "target": {"node": 2, "path": "rotation"}}],
    "samplers": [{"input": 5, "output": 6},
                 {"input": 5, "output": 7, "interpolation": "STEP"}]}],
"buffers": [{"uri": "skin.bin", "byteLength": 296}],
"bufferViews": [{"buffer": 0, "byteLength": 36},
                {"buffer": 0, "byteOffset": 36, "byteLength": 6},
                {"buffer": 0, "byteOffset": 44, "byteLength": 12},
                {"buffer": 0, "byteOffset": 56, "byteLength": 48},
                {"buffer": 0, "byteOffset": 104, "byteLength": 128},
                {"buffer": 0, "byteOffset": 232, "byteLength": 8},
                {"buffer": 0, "byteOffset": 240, "byteLength": 24},
                {"buffer": 0, "byteOffset": 264, "byteLength": 32}],
"accessors": [{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3"},
              {"bufferView": 1, "componentType": 5123, "count": 3, "type": "SCALAR"},
              {"bufferView": 2, "componentType": 5121, "count": 3, "type": "VEC4"},
              {"bufferView": 3, "componentType": 5126, "count": 3, "type": "VEC4"},
              {"bufferView": 4, "componentType": 5126, "count": 2, "type": "MAT4"},
              {"bufferView": 5, "componentType": 5126, "count": 2, "type": "SCALAR"},
              {"bufferView": 6, "componentType": 5126, "count": 2, "type": "VEC3"},
              {"bufferView": 7, "componentType": 5126, "count": 2, "type": "VEC4"}]
}"#;

/// Where the parts of the buffer begin.
const JOINTS_AT: usize = 44;
const WEIGHTS_AT: usize = 56;
const TIMES_AT: usize = 232;

fn floats(data: &mut Vec<u8>, values: &[f32]) {
    for value in values {
        data.extend_from_slice(&value.to_le_bytes());
    }
}

fn data() -> Vec<u8> {
    let mut data = Vec::new();
    floats(&mut data, &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, -1.0]);
    for index in [0_u16, 1, 2] {
        data.extend_from_slice(&index.to_le_bytes());
    }
    data.extend_from_slice(&[0, 0]);
    data.extend_from_slice(&[0, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0]);
    // Weights that do not add up to 1 yet.
    floats(&mut data, &[3.0, 1.0, 0.0, 0.0]);
    floats(&mut data, &[1.0, 0.0, 0.0, 0.0]);
    floats(&mut data, &[0.25, 0.25, 0.25, 0.25]);
    floats(&mut data, &Mat4::IDENTITY.to_cols_array());
    floats(
        &mut data,
        &Mat4::from_translation(Vec3::new(0.0, -1.0, 0.0)).to_cols_array(),
    );
    floats(&mut data, &[0.0, 0.5]);
    floats(&mut data, &[0.0, 0.0, 0.0, 0.0, 2.0, 0.0]);
    floats(&mut data, &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 2.0, 0.0]);
    data
}

fn changed(from: &str, to: &str) -> String {
    assert!(SKINNED.contains(from), "{from}");
    SKINNED.replacen(from, to, 1)
}

fn load_with(folder: &Folder, gltf: &str, bytes: &[u8]) -> Result<Model, ModelError> {
    folder.write("skin.bin", bytes);
    load(&folder.write("model.gltf", gltf.as_bytes()))
}

fn load_json(gltf: &str) -> Result<Model, ModelError> {
    load_with(&Folder::new(), gltf, &data())
}

fn assert_error(result: Result<Model, ModelError>, part: &str) {
    let message = result.expect_err(part).to_string();
    assert!(message.contains(part), "{part}: {message}");
}

/// Loads with exactly one warning, which says `part`.
fn warned(gltf: &str, part: &str) -> Model {
    let model = load_json(gltf).expect(part);
    assert_eq!(model.warnings.len(), 1, "{:?}", model.warnings);
    assert!(model.warnings[0].contains(part), "{}", model.warnings[0]);
    model
}

/// The error of the skinned triangle with `bytes` at `at` in its buffer.
fn assert_data_error(at: usize, bytes: &[u8], part: &str) {
    let mut data = data();
    data[at..at + bytes.len()].copy_from_slice(bytes);
    assert_error(load_with(&Folder::new(), SKINNED, &data), part);
}

#[test]
fn reads_a_skin_weights_and_clips() {
    let model = load_json(SKINNED).expect("loads");
    assert!(model.warnings.is_empty(), "{:?}", model.warnings);
    let skin = model.skin.expect("a skin");
    assert_eq!(skin.joints, [1, 2]);
    assert_eq!(
        skin.inverse_bind[1],
        Mat4::from_translation(Vec3::new(0.0, -1.0, 0.0))
    );
    assert!(model.nodes[0].skinned && !model.nodes[1].skinned);
    let primitive = &model.meshes[0].primitives[0];
    assert_eq!(primitive.joints, [[0, 1, 0, 0], [1, 0, 0, 0], [0; 4]]);
    assert_eq!(
        primitive.weights,
        [[0.75, 0.25, 0.0, 0.0], [1.0, 0.0, 0.0, 0.0], [0.25; 4]]
    );
    let [clip] = &model.clips[..] else {
        panic!("{:?}", model.clips);
    };
    assert_eq!((clip.name.as_str(), clip.length), ("wave", 0.5));
    let translation = clip.joints[0].translation.as_ref().expect("moves");
    assert!(!translation.step);
    assert_eq!(translation.times, [0.0, 0.5]);
    assert_eq!(translation.values, [Vec3::ZERO, Vec3::new(0.0, 2.0, 0.0)]);
    // The second turn is stored with length 2.
    let rotation = clip.joints[1].rotation.as_ref().expect("turns");
    assert!(rotation.step);
    assert_eq!(
        rotation.values,
        [Quat::IDENTITY, Quat::from_xyzw(0.0, 0.0, 1.0, 0.0)]
    );
    assert!(clip.joints[0].rotation.is_none() && clip.joints[1].scale.is_none());

    // A clip without a name gets one; a skin without matrices has identities.
    let model = load_json(&changed(r#""name": "wave","#, "")).expect("loads");
    assert_eq!(model.clips[0].name, "clip 0");
    let model = load_json(&changed(r#", "inverseBindMatrices": 4"#, "")).expect("loads");
    assert_eq!(
        model.skin.expect("a skin").inverse_bind,
        [Mat4::IDENTITY; 2]
    );
}

#[test]
fn refuses_bad_joints_and_weights() {
    assert_data_error(JOINTS_AT, &[2], "no joint 2");
    // Also where the weight is nothing.
    assert_data_error(JOINTS_AT + 3, &[200], "no joint 200");
    for value in [f32::NAN, f32::INFINITY] {
        assert_data_error(WEIGHTS_AT, &value.to_le_bytes(), "not finite");
    }
    assert_data_error(WEIGHTS_AT, &(-1.0_f32).to_le_bytes(), "negative weight");
    assert_data_error(WEIGHTS_AT + 16, &0.0_f32.to_le_bytes(), "none at all");
}

#[test]
fn refuses_key_times_that_do_not_grow() {
    for (first, second) in [(0.0_f32, 0.0_f32), (0.5, 0.25), (-1.0, 0.5)] {
        let bytes = [first.to_le_bytes(), second.to_le_bytes()].concat();
        assert_data_error(TIMES_AT, &bytes, "do not grow");
    }
    assert_data_error(TIMES_AT, &f32::NAN.to_le_bytes(), "not finite");
}

#[test]
fn refuses_sizes_that_do_not_fit() {
    let count = |accessor: &str, count: usize, kind: &str| {
        changed(
            &format!(r#"{accessor}, "count": {count}, "type": "{kind}""#),
            &format!(r#"{accessor}, "count": {}, "type": "{kind}""#, count - 1),
        )
    };
    let joints = count(r#""bufferView": 2, "componentType": 5121"#, 3, "VEC4");
    assert_error(load_json(&joints), "differ in length");
    let weights = count(r#""bufferView": 3, "componentType": 5126"#, 3, "VEC4");
    assert_error(load_json(&weights), "differ in length");
    let matrices = count(r#""bufferView": 4, "componentType": 5126"#, 2, "MAT4");
    assert_error(load_json(&matrices), "do not fit the joints");
    let values = count(r#""bufferView": 6, "componentType": 5126"#, 2, "VEC3");
    assert_error(load_json(&values), "differ in number");
    for missing in [r#", "WEIGHTS_0": 3"#, r#""JOINTS_0": 2, "#] {
        assert_error(load_json(&changed(missing, "")), "no joints and weights");
    }
    assert_error(
        load_json(&changed(r#""output": 7"#, r#""output": 6"#)),
        "wrong type",
    );
    let twice = changed(
        r#""node": 2, "path": "rotation""#,
        r#""node": 1, "path": "translation""#,
    );
    assert_error(load_json(&twice), "twice");
}

#[test]
fn refuses_numbers_that_name_nothing() {
    for (from, to, part) in [
        (r#""skin": 0"#, r#""skin": 9"#, "no skin 9"),
        (r#""joints": [1, 2]"#, r#""joints": [1, 9]"#, "no node 9"),
        (r#""joints": [1, 2]"#, r#""joints": [1, 1]"#, "joint twice"),
        (r#""joints": [1, 2]"#, r#""joints": []"#, "no joints"),
        (r#""nodes": [0, 1]"#, r#""nodes": [0]"#, "not in the scene"),
        (r#""node": 2"#, r#""node": 9"#, "no node 9"),
        (r#""sampler": 1"#, r#""sampler": 9"#, "no sampler 9"),
        (r#""input": 5"#, r#""input": 9"#, "no accessor 9"),
        (r#""STEP""#, r#""SMOOTH""#, "interpolation"),
        (r#""rotation"}"#, r#""colour"}"#, "animation path"),
    ] {
        assert_error(load_json(&changed(from, to)), part);
    }
}

#[test]
fn leaves_out_what_it_cannot_do_with_a_warning() {
    let more = changed(
        r#""WEIGHTS_0": 3}"#,
        r#""WEIGHTS_0": 3, "JOINTS_1": 2, "WEIGHTS_1": 3}"#,
    );
    let model = warned(&more, "4 joints");
    assert_eq!(
        model.meshes[0].primitives[0].weights[0],
        [0.75, 0.25, 0.0, 0.0]
    );

    let cubic = changed(r#""STEP""#, r#""CUBICSPLINE""#);
    let model = warned(&cubic, "CUBICSPLINE");
    assert!(model.clips[0].joints[1].rotation.is_none());
    assert!(model.clips[0].joints[0].translation.is_some());

    let morph = changed(
        r#""indices": 1}"#,
        r#""indices": 1, "targets": [{"POSITION": 0}]}"#,
    );
    warned(&morph, "morph targets");
    let morph = changed(r#""rotation"}"#, r#""weights"}"#);
    let model = warned(&morph, "morph targets");
    assert!(model.clips[0].joints[1].rotation.is_none());

    // The node of the mesh is not a joint.
    let outside = changed(r#""node": 2"#, r#""node": 0"#);
    let model = warned(&outside, "no joints of the skin");
    assert_eq!(model.clips.len(), 1);

    // A clip of which nothing stays is left out whole.
    let nothing = changed(r#""node": 1"#, r#""node": 0"#).replace(r#""node": 2"#, r#""node": 0"#);
    let model = load_json(&nothing).expect("loads");
    assert!(model.clips.is_empty());
    assert!(
        model
            .warnings
            .iter()
            .any(|w| w.contains("`wave` is left out"))
    );

    // Without a skinned node there is no skin and no clip, and the weights are not read.
    let still = changed(r#", "skin": 0"#, "");
    let model = load_json(&still).expect("loads");
    assert_eq!(model.skin, None);
    assert!(model.clips.is_empty());
    assert!(model.meshes[0].primitives[0].joints.is_empty());
}

#[test]
fn refuses_a_second_skin() {
    let two = changed(
        r#""inverseBindMatrices": 4}]"#,
        r#""inverseBindMatrices": 4}, {"joints": [1]}]"#,
    );
    assert_error(load_json(&two), "more than one skin");
}

#[test]
fn ignores_the_transforms_above_a_skinned_mesh() {
    let plain = load_json(SKINNED).expect("loads");
    let moved = changed(
        r#"{"name": "body", "mesh": 0, "skin": 0}"#,
        r#"{"name": "body", "mesh": 0, "skin": 0, "translation": [5, 0, 0], "scale": [3, 3, 3]}"#,
    );
    let moved = load_json(&moved).expect("loads");
    assert_eq!(moved.bounds, plain.bounds);
    assert_eq!(moved.bounds.map(|b| b.max), Some(Vec3::new(1.0, 0.0, 0.0)));
}

#[test]
fn keeps_the_limits_of_skins_and_clips() {
    let too_large = |gltf: &str, bytes: &[u8]| match load_with(&Folder::new(), gltf, bytes) {
        Err(ModelError::TooLarge { what, .. }) => what,
        other => panic!("{other:?}"),
    };
    let joints = vec!["1"; MAX_JOINTS + 1].join(",");
    let gltf = changed("[1, 2]", &format!("[{joints}]"));
    assert_eq!(too_large(&gltf, &data()), "joints");

    let clip = r#"{"channels": [], "samplers": []}, "#;
    let gltf = changed(
        r#""animations": ["#,
        &format!(r#""animations": [{}"#, clip.repeat(MAX_CLIPS)),
    );
    assert_eq!(too_large(&gltf, &data()), "clips");

    let mut long = data();
    long[TIMES_AT + 4..TIMES_AT + 8].copy_from_slice(&(MAX_CLIP_SECONDS + 1.0).to_le_bytes());
    assert_eq!(too_large(SKINNED, &long), "seconds in a clip");

    // Two channels read the same times: each counts.
    let keys = changed(
        r#""count": 2, "type": "SCALAR""#,
        &format!(r#""count": {}, "type": "SCALAR""#, MAX_KEYS + 1),
    );
    assert_eq!(too_large(&keys, &data()), "keys of animations");
}

/// The rigged characters that ship, with the clips of `make_rig.py` at 30 frames a second.
#[test]
fn loads_the_rigged_characters() {
    let clips = [
        ("idle", 90),
        ("walk", 30),
        ("run", 20),
        ("aim", 90),
        ("shoot", 10),
        ("reload", 90),
        ("death", 42),
    ];
    for name in ["soldier_rigged.glb", "raider_rigged.glb"] {
        let path: PathBuf = shipped("models").join(name);
        let model = load(&path).expect("loads");
        assert!(model.warnings.is_empty(), "{:?}", model.warnings);
        let skin = model.skin.as_ref().expect("a skin");
        assert_eq!((skin.joints.len(), skin.inverse_bind.len()), (36, 36));

        let found: Vec<&str> = model.clips.iter().map(|clip| clip.name.as_str()).collect();
        assert_eq!(found, clips.map(|clip| clip.0), "{name}");
        for (clip, (_, frames)) in model.clips.iter().zip(clips) {
            assert!((clip.length - frames as f32 / 30.0).abs() < 1e-5, "{name}");
            assert_eq!(clip.joints.len(), 36);
            assert!(clip.joints.iter().all(|joint| {
                joint.translation.is_some() && joint.rotation.is_some() && joint.scale.is_some()
            }));
        }

        let mut vertices = 0;
        for primitive in model.meshes.iter().flat_map(|mesh| &mesh.primitives) {
            assert_eq!(primitive.joints.len(), primitive.positions.len());
            assert_eq!(primitive.weights.len(), primitive.positions.len());
            assert!(primitive.joints.iter().flatten().all(|&joint| joint < 36));
            for weights in &primitive.weights {
                assert!((weights.iter().sum::<f32>() - 1.0).abs() < 1e-6);
            }
            vertices += primitive.positions.len();
        }
        assert!(vertices > 10_000, "{vertices}");

        // In the modelled pose the joints move nothing: each stands where its matrix undoes.
        let mut world: Vec<Mat4> = Vec::new();
        for node in &model.nodes {
            let placed = node
                .parent
                .map_or(node.transform, |parent| world[parent] * node.transform);
            world.push(placed);
        }
        for (&joint, &inverse_bind) in skin.joints.iter().zip(&skin.inverse_bind) {
            let moved = world[joint] * inverse_bind;
            assert!(moved.abs_diff_eq(Mat4::IDENTITY, 1e-4), "{name}: {moved}");
        }
    }
}
