// Mesh shader (slice spec section 3.3): model/view/projection transform,
// Lambert lighting with one directional light plus constant ambient, flat material colour.

struct Uniforms {
    view_proj: mat4x4<f32>,
    model: mat4x4<f32>,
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

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) world_normal: vec3<f32>,
}

@vertex
fn vs_main(in: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    let world_position = u.model * vec4<f32>(in.position, 1.0);
    out.clip_position = u.view_proj * world_position;
    // The model matrix has no non-uniform scale, so it can transform normals directly.
    out.world_normal = (u.model * vec4<f32>(in.normal, 0.0)).xyz;
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let n = normalize(in.world_normal);
    let diffuse = max(dot(n, normalize(u.light_dir.xyz)), 0.0);
    let lighting = u.ambient.x + diffuse;
    return vec4<f32>(u.base_color.rgb * lighting, 1.0);
}
