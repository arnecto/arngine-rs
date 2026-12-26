// The models of a level (`render/models.rs`), joined after `scene.wgsl`: a mesh with a base
// colour and its texture, lit and shadowed like the rest of the scene. Their shadows are
// drawn by `vs_shadow` and `vs_shadow_far` of the scene. `skinned.wgsl` has what bones move.
//
// The `a` of an instance's colour is a code: 0 a model as it is, 1 selected in the editor,
// 2 the box that stands for a file that cannot be drawn, 3 that box, selected.

struct ModelMaterial {
    // Linear; the factor of the texture.
    base_colour: vec4<f32>,
}

@group(2) @binding(0) var<uniform> model_material: ModelMaterial;
@group(2) @binding(1) var model_texture: texture_2d<f32>;
@group(2) @binding(2) var model_sampler: sampler;

struct ModelOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) world_normal: vec3<f32>,
    @location(1) world_position: vec3<f32>,
    @location(2) @interpolate(flat) code: f32,
    @location(3) uv: vec2<f32>,
}

@vertex
fn vs_model(in: VertexInput, inst: InstanceInput, @location(7) uv: vec2<f32>) -> ModelOutput {
    return model_vertex(in, inst, uv);
}

fn model_vertex(in: VertexInput, inst: InstanceInput, uv: vec2<f32>) -> ModelOutput {
    let base = placed(in, inst);
    var out: ModelOutput;
    out.clip_position = base.clip_position;
    out.world_normal = base.world_normal;
    out.world_position = base.world_position;
    out.code = base.colour.a;
    out.uv = uv;
    return out;
}

@fragment
fn fs_model(in: ModelOutput) -> @location(0) vec4<f32> {
    var albedo = textureSample(model_texture, model_sampler, in.uv).rgb * model_material.base_colour.rgb;
    let code = u32(in.code + 0.5);
    if (code >= 2u) {
        // Magenta and black stripes: not to be taken for a model.
        let stripe = fract((in.world_position.x + in.world_position.y + in.world_position.z) * 2.0);
        albedo = select(vec3<f32>(0.9, 0.0, 0.8), vec3<f32>(0.02), stripe > 0.5);
    }
    if ((code & 1u) == 1u) {
        albedo = mix(albedo, vec3<f32>(1.0, 0.9, 0.15), 0.45);
    }
    let flat_normal = face_normal(in.world_position);
    var n = unit_or(in.world_normal, flat_normal);
    // Both sides of a face are drawn.
    if (dot(n, flat_normal) < 0.0) {
        n = -n;
    }
    return lit(in.world_position, n, flat_normal, u.unshaded.x, matte(albedo));
}
