// Mesh shader (slice spec sections 3.2 and 3.3, milestone 2 shadows and textures):
// one mesh drawn instanced for every entity. Model transform from per-instance
// position and uniform scale, then view/projection; Lambert lighting with one
// directional light plus constant ambient; material colour factor times the
// base-colour texture times the per-instance tint. The directional light casts
// shadows through a shadow map rendered by `vs_shadow`.

struct Uniforms {
    view_proj: mat4x4<f32>,
    // xyz: unit direction pointing from the surface towards the light.
    light_dir: vec4<f32>,
    // rgb: flat material colour from the glTF file.
    base_color: vec4<f32>,
    // x: constant ambient intensity.
    ambient: vec4<f32>,
    // Orthographic view-projection of the light (shadow map space).
    light_view_proj: mat4x4<f32>,
    // x: unused.
    // y: normal offset in world units (one shadow-map texel).
    // z: constant depth bias in light-space depth units.
    shadow: vec4<f32>,
}

// Set to false at pipeline creation by `--no-shadows`, so the shadow lookup is
// compiled out instead of merely skipped (its presence alone slows the shader).
override SHADOWS: bool = true;

@group(0) @binding(0) var<uniform> u: Uniforms;
@group(1) @binding(0) var shadow_map: texture_depth_2d;
@group(1) @binding(1) var shadow_sampler: sampler_comparison;
// Base-colour texture (sRGB format, so samples are linear) and its trilinear sampler.
@group(1) @binding(2) var base_color_texture: texture_2d<f32>;
@group(1) @binding(3) var base_color_sampler: sampler;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    // TEXCOORD_0; the shadow pass ignores it.
    @location(5) uv: vec2<f32>,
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
    @location(2) world_position: vec3<f32>,
    @location(3) uv: vec2<f32>,
}

// Model matrix = translate(offset) * scale(scale), applied directly.
fn world_position(in: VertexInput, inst: InstanceInput) -> vec4<f32> {
    return vec4<f32>(in.position * inst.scale + inst.offset, 1.0);
}

@vertex
fn vs_main(in: VertexInput, inst: InstanceInput) -> VertexOutput {
    var out: VertexOutput;
    let world = world_position(in, inst);
    out.clip_position = u.view_proj * world;
    // Uniform scale and no rotation, so the model transform leaves normals unchanged.
    out.world_normal = in.normal;
    out.tint = inst.tint;
    out.world_position = world.xyz;
    out.uv = in.uv;
    return out;
}

// Depth-only shadow pass: the same instanced mesh seen from the light.
@vertex
fn vs_shadow(in: VertexInput, inst: InstanceInput) -> @builtin(position) vec4<f32> {
    return u.light_view_proj * world_position(in, inst);
}

// Fraction of light reaching `world` (1 = fully lit): 3x3 percentage-closer
// filtering with equal weights. Points outside the light's frustum are lit.
fn shadow_factor(world: vec3<f32>, n: vec3<f32>) -> f32 {
    // Normal offset: move the lookup point one texel along the surface normal.
    let offset_position = world + n * u.shadow.y;
    let clip = u.light_view_proj * vec4<f32>(offset_position, 1.0);
    let ndc = clip.xyz / clip.w;
    // NDC y points up, texture v points down.
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    let reference = ndc.z - u.shadow.z;
    let texel = 1.0 / vec2<f32>(textureDimensions(shadow_map));
    // Sampled unconditionally so every lookup stays in uniform control flow.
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
    let lighting = u.ambient.x + diffuse * shadow;
    let albedo = textureSample(base_color_texture, base_color_sampler, in.uv).rgb;
    return vec4<f32>(u.base_color.rgb * albedo * in.tint * lighting, 1.0);
}
