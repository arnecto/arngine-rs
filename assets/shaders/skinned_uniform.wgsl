// As `skinned_storage.wgsl`, for a graphics card without storage buffers in the vertex shader:
// a uniform block, which holds 64 KB, so as many models as fit are drawn at a time.

struct Poses {
    // x: joints of a model.
    header: vec4<f32>,
    // Three rows for each joint of each model: `UNIFORM_ROWS` in `render/skinning.rs`.
    rows: array<vec4<f32>, 4095>,
}

@group(3) @binding(0) var<uniform> poses: Poses;
