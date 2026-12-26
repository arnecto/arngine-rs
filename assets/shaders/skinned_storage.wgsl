// The poses of the skinned models of one file (`render/skinning.rs`), for `skinned.wgsl`: all
// of them in one storage buffer, however many there are.

struct Poses {
    // x: joints of a model.
    header: vec4<f32>,
    // Three rows for each joint of each model.
    rows: array<vec4<f32>>,
}

@group(3) @binding(0) var<storage, read> poses: Poses;
