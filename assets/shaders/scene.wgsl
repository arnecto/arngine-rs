// The engine's scene shader: what every picture of a scene is made of, whatever a module
// draws in it. Meshes with their own model matrix, lit by the sun and by a sky and ground
// hemisphere, with sun shadows from two shadow maps (a sharp one around the point the scene
// is about, a wide one for the rest) rendered by `vs_shadow` and `vs_shadow_far`, soft shades
// on the ground, and a sky gradient behind everything.
//
// WGSL has no imports, so the engine joins a module's own shader file after this one
// (`shader.rs`): a module uses the functions, structures and entry points here, and
// its names must differ from them. Bind groups 0 and 1 are the engine's; those of a module
// begin at 2.

// A soft shade on the ground under a thing that stands close above it.
struct GroundShade {
    // xy: its centre (x, z); zw: its heading (x, z), of length 1.
    place: vec4<f32>,
    // x: how much of the sky it hides from the ground; yz: half its size along and across
    // the heading (m), without the soft edge.
    shape: vec4<f32>,
}

// Room for this many of them: `MAX_GROUND_SHADES` in `render/shade.rs`.
const MAX_GROUND_SHADES: u32 = 16u;

struct Uniforms {
    view_proj: mat4x4<f32>,
    inverse_view_proj: mat4x4<f32>,
    // Orthographic view-projections of the light: the sharp one, and the wide one.
    light_near: mat4x4<f32>,
    light_far: mat4x4<f32>,
    // xyz: direction pointing from the surface towards the sun.
    light_dir: vec4<f32>,
    // x, y: normal offset (m) and depth bias of the near map; z, w: of the far one.
    shadow: vec4<f32>,
    // xyz: camera position.
    eye: vec4<f32>,
    // Two values that are always the same, but not constants of the shader: a driver
    // simplifies arithmetic with constants, and then rounds a few pixels another way.
    // How a matte surface answers the light: x: strength and y: sharpness of its highlight,
    // zw: how much it mirrors, head on and at grazing angles.
    matte: vec4<f32>,
    // x: the share of the sky light that reaches what nothing shades: 1.
    unshaded: vec4<f32>,
    // x: how many entries of `shades` are in use.
    shade_count: vec4<f32>,
    shades: array<GroundShade, MAX_GROUND_SHADES>,
    // The light and sky of the level (`environment.rs`). With nothing set, the factors are 1
    // and every other value 0, which leaves the colours below exactly as they are.
    // rgb: the colour of the sun; a: 1 where it takes the place of the one by its height.
    sun_tint: vec4<f32>,
    // As `sun_tint`: the sky straight up and at the horizon.
    zenith_tint: vec4<f32>,
    horizon_tint: vec4<f32>,
    // rgb: factor of the ambient light; w: factor of the sunlight.
    strength: vec4<f32>,
    // As `sun_tint`; without one, fog has the colour of the horizon.
    fog_tint: vec4<f32>,
    // x: 1 with fog; y: where it begins (m); z: 1 / its depth; w: its share of the sky at
    // the horizon.
    fog_range: vec4<f32>,
}

// Set to false at pipeline creation by `--no-shadows`.
override SHADOWS: bool = true;

@group(0) @binding(0) var<uniform> u: Uniforms;
@group(1) @binding(0) var shadow_near: texture_depth_2d;
@group(1) @binding(1) var shadow_sampler: sampler_comparison;
@group(1) @binding(2) var shadow_far: texture_depth_2d;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
}

// One per mesh instance.
struct InstanceInput {
    @location(2) model_0: vec4<f32>,
    @location(3) model_1: vec4<f32>,
    @location(4) model_2: vec4<f32>,
    @location(5) model_3: vec4<f32>,
    // rgb: colour; a: for `fs_main` the size of the checker squares in metres, 0 for none;
    // the fragment shader of a module may give it another meaning.
    @location(6) colour: vec4<f32>,
}

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) world_normal: vec3<f32>,
    @location(1) world_position: vec3<f32>,
    // The same at all corners; flat, so that codes in `a` arrive exactly.
    @location(2) @interpolate(flat) colour: vec4<f32>,
}

fn model_matrix(inst: InstanceInput) -> mat4x4<f32> {
    return mat4x4<f32>(inst.model_0, inst.model_1, inst.model_2, inst.model_3);
}

@vertex
fn vs_main(in: VertexInput, inst: InstanceInput) -> VertexOutput {
    return placed(in, inst);
}

fn placed(in: VertexInput, inst: InstanceInput) -> VertexOutput {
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
    return u.light_near * model_matrix(inst) * vec4<f32>(in.position, 1.0);
}

@vertex
fn vs_shadow_far(in: VertexInput, inst: InstanceInput) -> @builtin(position) vec4<f32> {
    return u.light_far * model_matrix(inst) * vec4<f32>(in.position, 1.0);
}

// 0 with the sun at the horizon, 1 from about 30 degrees up.
fn daylight() -> f32 {
    return smoothstep(0.02, 0.55, normalize(u.light_dir.xyz).y);
}

// A low sun is warmer.
fn sun_colour() -> vec3<f32> {
    let by_height = mix(vec3<f32>(1.0, 0.52, 0.24), vec3<f32>(0.92, 0.87, 0.80), daylight());
    return mix(by_height, u.sun_tint.rgb, u.sun_tint.a) * u.strength.w;
}

fn horizon_colour() -> vec3<f32> {
    let by_height = mix(vec3<f32>(0.62, 0.40, 0.30), vec3<f32>(0.50, 0.61, 0.76), daylight());
    return mix(by_height, u.horizon_tint.rgb, u.horizon_tint.a);
}

fn sky_above(height: f32) -> vec3<f32> {
    let by_height = mix(vec3<f32>(0.09, 0.14, 0.32), vec3<f32>(0.15, 0.29, 0.60), daylight());
    let zenith = mix(by_height, u.zenith_tint.rgb, u.zenith_tint.a);
    return mix(horizon_colour(), zenith, sqrt(clamp(height, 0.0, 1.0)));
}

// What is mirrored in a direction: the sky, or the ground below the horizon.
fn surroundings(direction: vec3<f32>) -> vec3<f32> {
    let ground = vec3<f32>(0.11, 0.105, 0.095) * mix(0.6, 1.0, daylight());
    return mix(ground, sky_above(direction.y), smoothstep(-0.12, 0.08, direction.y));
}

// Light from all around: the sky from above, the bounce off the ground from below.
fn ambient(n: vec3<f32>) -> vec3<f32> {
    let sky = mix(vec3<f32>(0.25, 0.25, 0.30), vec3<f32>(0.26, 0.31, 0.41), daylight());
    let ground = vec3<f32>(0.18, 0.155, 0.125) * mix(0.7, 1.0, daylight());
    return mix(ground, sky, n.y * 0.5 + 0.5) * u.strength.rgb;
}

fn fog_colour() -> vec3<f32> {
    return mix(horizon_colour(), u.fog_tint.rgb, u.fog_tint.a);
}

// The share of fog between the camera and the point `world`.
fn fog_amount(world: vec3<f32>) -> f32 {
    let distance = length(u.eye.xyz - world);
    return u.fog_range.x * clamp((distance - u.fog_range.y) * u.fog_range.z, 0.0, 1.0);
}

// `colour`, of the point `world` and as it goes to the screen, seen through the fog. It comes
// after all other arithmetic: mixed into the light before `shoulder`, even by 0, it made a
// driver round a few pixels another way.
fn fogged(colour: vec3<f32>, world: vec3<f32>) -> vec3<f32> {
    return colour + (shoulder(fog_colour()) - colour) * fog_amount(world);
}

// Leaves colours as they are and rounds off the highlights above 0.8.
fn shoulder(colour: vec3<f32>) -> vec3<f32> {
    let high = vec3<f32>(0.8) + 0.2 * (1.0 - exp(-max(colour - 0.8, vec3<f32>(0.0)) * 5.0));
    return select(colour, high, colour > vec3<f32>(0.8));
}

// `v` at length 1, or `other` where it has no direction (a face of no area).
fn unit_or(v: vec3<f32>, other: vec3<f32>) -> vec3<f32> {
    let squared = dot(v, v);
    return select(other, v / sqrt(squared), squared > 1.0e-20);
}

// The face normal from the neighbouring pixels, turned towards the camera.
fn face_normal(world: vec3<f32>) -> vec3<f32> {
    let towards = u.eye.xyz - world;
    let n = unit_or(cross(dpdx(world), dpdy(world)), normalize(towards));
    return select(-n, n, dot(n, towards) >= 0.0);
}

// Nine taps `spread` texels apart, each a filtered comparison of four texels.
fn filtered(map: texture_depth_2d, uv: vec2<f32>, reference: f32, spread: f32) -> f32 {
    let step = spread / vec2<f32>(textureDimensions(map));
    var lit = 0.0;
    for (var y = -1; y <= 1; y += 1) {
        for (var x = -1; x <= 1; x += 1) {
            let tap = uv + vec2<f32>(f32(x), f32(y)) * step;
            lit += textureSampleCompareLevel(map, shadow_sampler, tap, reference);
        }
    }
    return lit / 9.0;
}

fn shadow_uv(ndc: vec3<f32>) -> vec2<f32> {
    return vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
}

// Fraction of sunlight reaching `world`, a point of a face with the normal `n`; points
// outside both maps are lit. A thing inside the near map has its whole shadow there at any
// sun elevation, because a shadow lies along the light.
fn shadow_factor(world: vec3<f32>, n: vec3<f32>) -> f32 {
    let near = (u.light_near * vec4<f32>(world + n * u.shadow.x, 1.0)).xyz;
    if (all(abs(near.xy) < vec2<f32>(0.99)) && near.z >= 0.0 && near.z <= 1.0) {
        return filtered(shadow_near, shadow_uv(near), near.z - u.shadow.y, 1.6);
    }
    let far = (u.light_far * vec4<f32>(world + n * u.shadow.z, 1.0)).xyz;
    if (all(abs(far.xy) < vec2<f32>(1.0)) && far.z >= 0.0 && far.z <= 1.0) {
        return filtered(shadow_far, shadow_uv(far), far.z - u.shadow.w, 1.0);
    }
    return 1.0;
}

// Share of the sky that stays visible from a point of the ground: what each shade leaves of
// it, multiplied. A shade is even inside its size and ends 0.85 m outside of it.
fn open_sky(world: vec3<f32>) -> f32 {
    var open = 1.0;
    let count = min(u32(u.shade_count.x), MAX_GROUND_SHADES);
    for (var i = 0u; i < count; i += 1u) {
        let place = u.shades[i].place;
        let shape = u.shades[i].shape;
        let offset = world.xz - place.xy;
        let local = vec2<f32>(dot(offset, place.zw), dot(offset, vec2<f32>(-place.w, place.z)));
        let outside = length(max(abs(local) - shape.yz, vec2<f32>(0.0))) - 0.5;
        open *= 1.0 - shape.x * (1.0 - smoothstep(-0.5, 0.35, outside));
    }
    return open;
}

// How a surface answers the light.
struct Surface {
    albedo: vec3<f32>,
    // Highlight strength and sharpness.
    highlight: f32,
    sharpness: f32,
    // How much it mirrors, head on and at grazing angles, and in what colour.
    mirror: vec2<f32>,
    mirror_tint: vec3<f32>,
}

// A surface without gloss.
fn matte(albedo: vec3<f32>) -> Surface {
    return Surface(albedo, u.matte.x, u.matte.y, u.matte.zw, vec3<f32>(1.0));
}

// The colour of the point `world` of a surface with the shading normal `n`; its face has the
// normal `flat_normal`. `open`: the share of the sky light that reaches it; `u.unshaded.x`
// where no shade is looked up.
fn lit(world: vec3<f32>, n: vec3<f32>, flat_normal: vec3<f32>, open: f32, s: Surface) -> vec4<f32> {
    let to_light = normalize(u.light_dir.xyz);
    let view = normalize(u.eye.xyz - world);
    let diffuse = max(dot(n, to_light), 0.0);
    var shadow = 1.0;
    if (SHADOWS) {
        shadow = shadow_factor(world, flat_normal);
    }
    let sun = sun_colour() * shadow;
    let facing = clamp(dot(n, view), 0.0, 1.0);
    let fresnel = s.mirror.x + (s.mirror.y - s.mirror.x) * pow(1.0 - facing, 5.0);
    let halfway = normalize(to_light + view);
    let glint = s.highlight * pow(max(dot(n, halfway), 0.0), s.sharpness) * min(diffuse * 5.0, 1.0);
    var colour = s.albedo * (ambient(n) * open + sun * diffuse) * (1.0 - fresnel)
        + surroundings(reflect(-view, n)) * s.mirror_tint * fresnel + sun * glint;
    // The far ground fades into the horizon.
    let distance = length(u.eye.xyz - world);
    colour = mix(colour, horizon_colour(), 1.0 - exp(-max(distance - 40.0, 0.0) / 220.0));
    return vec4<f32>(fogged(shoulder(colour), world), 1.0);
}

// The engine's own things: closed matte boxes, some with a checker. The checkered ones are
// ground: only they show the shades on it.
@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    var albedo = in.colour.rgb;
    var open = 1.0;
    if (in.colour.a > 0.0) {
        // Darken every other square, so that motion over it is visible.
        let cell = floor(in.world_position.xz / in.colour.a);
        if (fract((cell.x + cell.y) * 0.5) > 0.25) {
            albedo *= 0.7;
        }
        open = open_sky(in.world_position);
    }
    let flat_normal = face_normal(in.world_position);
    let n = unit_or(in.world_normal, flat_normal);
    return lit(in.world_position, n, flat_normal, open, matte(albedo));
}

struct SkyOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) ndc: vec2<f32>,
}

// One triangle over the whole screen, at the far plane.
@vertex
fn vs_sky(@builtin(vertex_index) index: u32) -> SkyOutput {
    var out: SkyOutput;
    let ndc = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u)) * 2.0 - 1.0;
    out.clip_position = vec4<f32>(ndc, 1.0, 1.0);
    out.ndc = ndc;
    return out;
}

@fragment
fn fs_sky(in: SkyOutput) -> @location(0) vec4<f32> {
    let far = u.inverse_view_proj * vec4<f32>(in.ndc, 1.0, 1.0);
    let direction = normalize(far.xyz / far.w - u.eye.xyz);
    let towards = max(dot(direction, normalize(u.light_dir.xyz)), 0.0);
    let sun = sun_colour() * (pow(towards, 3000.0) + 0.12 * pow(towards, 40.0));
    // The fog of the far ground goes on into the sky and thins out above the horizon.
    let haze = u.fog_range.w * (1.0 - smoothstep(0.0, 0.35, direction.y));
    let colour = mix(sky_above(direction.y) + sun, fog_colour(), haze);
    return vec4<f32>(shoulder(colour), 1.0);
}
