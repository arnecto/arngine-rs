// Shader of the car scene (spec section 3.12): boxes with their own model matrix and
// colour, Lambert lighting with one directional light plus constant ambient, and
// shadows through a shadow map rendered by `vs_shadow` (3x3 filter, as in mesh.wgsl).

struct Uniforms {
    view_proj: mat4x4<f32>,
    // Orthographic view-projection of the light (shadow map space).
    light_view_proj: mat4x4<f32>,
    // xyz: direction pointing from the surface towards the light.
    light_dir: vec4<f32>,
    // x: ambient intensity, y: shadow normal offset (world units), z: depth bias.
    params: vec4<f32>,
}

// Set to false at pipeline creation by `--no-shadows`.
override SHADOWS: bool = true;

@group(0) @binding(0) var<uniform> u: Uniforms;
@group(1) @binding(0) var shadow_map: texture_depth_2d;
@group(1) @binding(1) var shadow_sampler: sampler_comparison;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
}

// One per box. The model matrix is rotation and translation only (no scale).
struct InstanceInput {
    @location(2) model_0: vec4<f32>,
    @location(3) model_1: vec4<f32>,
    @location(4) model_2: vec4<f32>,
    @location(5) model_3: vec4<f32>,
    // rgb: colour; a: checker cell size in metres (0 = plain).
    @location(6) colour: vec4<f32>,
}

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) world_normal: vec3<f32>,
    @location(1) world_position: vec3<f32>,
    @location(2) colour: vec4<f32>,
}

fn model_matrix(inst: InstanceInput) -> mat4x4<f32> {
    return mat4x4<f32>(inst.model_0, inst.model_1, inst.model_2, inst.model_3);
}

@vertex
fn vs_main(in: VertexInput, inst: InstanceInput) -> VertexOutput {
    var out: VertexOutput;
    let model = model_matrix(inst);
    let world = model * vec4<f32>(in.position, 1.0);
    out.clip_position = u.view_proj * world;
    out.world_normal = (model * vec4<f32>(in.normal, 0.0)).xyz;
    out.world_position = world.xyz;
    out.colour = inst.colour;
    return out;
}

@vertex
fn vs_shadow(in: VertexInput, inst: InstanceInput) -> @builtin(position) vec4<f32> {
    return u.light_view_proj * model_matrix(inst) * vec4<f32>(in.position, 1.0);
}

// Fraction of light reaching `world`; points outside the light's frustum are lit.
fn shadow_factor(world: vec3<f32>, n: vec3<f32>) -> f32 {
    let clip = u.light_view_proj * vec4<f32>(world + n * u.params.y, 1.0);
    let ndc = clip.xyz / clip.w;
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    let reference = ndc.z - u.params.z;
    let texel = 1.0 / vec2<f32>(textureDimensions(shadow_map));
    var lit = 0.0;
    for (var y = -1; y <= 1; y += 1) {
        for (var x = -1; x <= 1; x += 1) {
            let tap = uv + vec2<f32>(f32(x), f32(y)) * texel;
            lit += textureSampleCompare(shadow_map, shadow_sampler, tap, reference);
        }
    }
    let outside = any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0)) || ndc.z < 0.0
        || ndc.z > 1.0;
    return select(lit / 9.0, 1.0, outside);
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let n = normalize(in.world_normal);
    let diffuse = max(dot(n, normalize(u.light_dir.xyz)), 0.0);
    var shadow = 1.0;
    if (SHADOWS) {
        shadow = shadow_factor(in.world_position, n);
    }
    var albedo = in.colour.rgb;
    if (in.colour.a > 0.0) {
        // Darken every other square, so that motion over the ground is visible.
        let cell = floor(in.world_position.xz / in.colour.a);
        if (fract((cell.x + cell.y) * 0.5) > 0.25) {
            albedo *= 0.7;
        }
    }
    return vec4<f32>(albedo * (u.params.x + diffuse * shadow), 1.0);
}
