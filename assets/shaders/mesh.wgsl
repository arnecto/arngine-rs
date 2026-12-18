// Mesh shader (slice spec sections 3.2 and 3.3): one mesh drawn instanced for every
// entity. Model transform from per-instance position and uniform scale, then
// view/projection; Lambert lighting with one directional light plus constant ambient;
// flat material colour multiplied by the per-instance tint.

struct Uniforms {
    view_proj: mat4x4<f32>,
    // xyz: unit direction pointing from the surface towards the light.
    light_dir: vec4<f32>,
    // rgb: flat material colour from the glTF file.
    base_color: vec4<f32>,
    // x: constant ambient intensity.
    ambient: vec4<f32>,
}

@group(0) @binding(0) var<uniform> u: Uniforms;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
}

struct InstanceInput {
    @location(2) offset: vec3<f32>,
    @location(3) scale: f32,
    @location(4) tint: vec3<f32>,
}

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) world_normal: vec3<f32>,
    @location(1) tint: vec3<f32>,
}

@vertex
fn vs_main(in: VertexInput, inst: InstanceInput) -> VertexOutput {
    var out: VertexOutput;
    // Model matrix = translate(offset) * scale(scale), applied directly.
    let world_position = vec4<f32>(in.position * inst.scale + inst.offset, 1.0);
    out.clip_position = u.view_proj * world_position;
    // Uniform scale and no rotation, so the model transform leaves normals unchanged.
    out.world_normal = in.normal;
    out.tint = inst.tint;
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let n = normalize(in.world_normal);
    let diffuse = max(dot(n, normalize(u.light_dir.xyz)), 0.0);
    let lighting = u.ambient.x + diffuse;
    return vec4<f32>(u.base_color.rgb * in.tint * lighting, 1.0);
}
