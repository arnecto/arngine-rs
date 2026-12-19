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
    // xyz: camera position.
    eye: vec4<f32>,
    // rgb: colours of the lamps, for their remains.
    headlight: vec4<f32>,
    taillight: vec4<f32>,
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
    // rgb: colour; a: checker cell size in metres (0 = plain, below 0 = glowing, drawn
    // as it is).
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

// Colour of the inner side of the car's sheet metal, glass and parts.
const INSIDE: vec3<f32> = vec3<f32>(0.055, 0.052, 0.05);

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
fn fs_main(in: VertexOutput, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    if (in.colour.a < 0.0) {
        return vec4<f32>(in.colour.rgb, 1.0);
    }
    // A back face is the inside of the car; it is lit on the side that is seen.
    let n = normalize(in.world_normal) * select(-1.0, 1.0, front);
    let diffuse = max(dot(n, normalize(u.light_dir.xyz)), 0.0);
    var shadow = 1.0;
    if (SHADOWS) {
        shadow = shadow_factor(in.world_position, n);
    }
    var albedo = select(INSIDE, in.colour.rgb, front);
    if (in.colour.a > 0.0) {
        // Darken every other square, so that motion over the ground is visible.
        let cell = floor(in.world_position.xz / in.colour.a);
        if (fract((cell.x + cell.y) * 0.5) > 0.25) {
            albedo *= 0.7;
        }
    }
    return vec4<f32>(albedo * (u.params.x + diffuse * shadow), 1.0);
}

// Windows and broken lamps. Their vertices carry, in place of a normal, the position in
// the pane (metres from where the cracks start) and a code: what to draw (0 cracked
// window, 1 broken headlight, 2 broken tail lamp, 3 intact window) plus a fraction that
// varies the crack pattern.
struct PaneOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) pane: vec3<f32>,
    @location(1) world_position: vec3<f32>,
    @location(2) colour: vec4<f32>,
}

@vertex
fn vs_pane(in: VertexInput, inst: InstanceInput) -> PaneOutput {
    var out: PaneOutput;
    let world = model_matrix(inst) * vec4<f32>(in.position, 1.0);
    out.clip_position = u.view_proj * world;
    out.pane = in.normal;
    out.world_position = world.xyz;
    out.colour = inst.colour;
    return out;
}

fn hash(p: vec2<f32>) -> f32 {
    var q = fract(vec3<f32>(p.xyx) * 0.1031);
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}

// Irregular cells: x = distance to the border between the two nearest, y = a random
// number of the nearest one.
fn cells(p: vec2<f32>) -> vec2<f32> {
    let base = floor(p);
    var first = 8.0;
    var second = 8.0;
    var id = 0.0;
    for (var y = -1; y <= 1; y += 1) {
        for (var x = -1; x <= 1; x += 1) {
            let cell = base + vec2<f32>(f32(x), f32(y));
            let point = cell + vec2<f32>(hash(cell), hash(cell + 17.0));
            let d = distance(p, point);
            if (d < first) {
                second = first;
                first = d;
                id = hash(cell + 41.0);
            } else if (d < second) {
                second = d;
            }
        }
    }
    return vec2<f32>(second - first, id);
}

// How much of a crack `width` metres wide a pixel `pixel` metres across shows at
// `distance` from it. Thin lines fade instead of flickering.
fn line_cover(distance: f32, width: f32, pixel: f32) -> f32 {
    let half = max(width, pixel) * 0.5;
    return (1.0 - smoothstep(half, half + pixel * 0.7, distance)) * min(width * 1.4 / pixel, 0.85);
}

// Coverage by the cracks of a pane: rays from the point of the hit, rings of broken
// chords around it and a fine web close to it.
fn crack_lines(p: vec2<f32>, seed: f32, pixel: f32) -> f32 {
    let r = length(p);
    let angle = atan2(p.y, p.x) / 6.2831853 + 0.5;
    // The rays wander a little.
    let wander = (hash(vec2<f32>(floor(r * 14.0), seed * 31.0)) - 0.5) * 0.012;
    let rays = 13.0;
    let at = fract(angle + wander / (1.0 + r * 4.0)) * rays;
    var nearest = 8.0;
    for (var i = -1; i <= 1; i += 1) {
        let k = floor(at) + f32(i);
        let wrapped = k - floor(k / rays) * rays;
        let position = k + 0.15 + 0.7 * hash(vec2<f32>(wrapped, seed * 97.0));
        nearest = min(nearest, abs(at - position) / rays * 6.2831853 * r);
    }
    var cover = line_cover(nearest, 0.005, pixel);
    let sector = floor(at);
    let ring = r / 0.11 + hash(vec2<f32>(sector, seed * 53.0)) * 0.8;
    let number = floor(ring + 0.5);
    if (number >= 1.0 && number <= 5.0 && hash(vec2<f32>(sector, number + seed * 7.0)) > 0.25) {
        cover = max(cover, line_cover(abs(ring - number) * 0.11, 0.004, pixel));
    }
    let web = cells(p * 38.0 + seed * 100.0).x / 38.0;
    cover = max(cover, line_cover(web, 0.003, pixel) * (1.0 - smoothstep(0.08, 0.24, r)));
    return cover;
}

// The face normal from the neighbouring pixels, turned towards the camera.
fn pane_normal(world: vec3<f32>) -> vec3<f32> {
    let n = normalize(cross(dpdx(world), dpdy(world)));
    return select(-n, n, dot(n, u.eye.xyz - world) >= 0.0);
}

// Share of the light behind that clear glass keeps back, seen head on.
const GLASS_OPACITY: f32 = 0.3;
// What the glass mirrors.
const SKY_ZENITH: vec3<f32> = vec3<f32>(0.22, 0.34, 0.55);
const SKY_HORIZON: vec3<f32> = vec3<f32>(0.55, 0.62, 0.7);
const GROUND_SEEN: vec3<f32> = vec3<f32>(0.08, 0.085, 0.08);

// Windows, blended with premultiplied alpha: the tint covers part of what is behind, and
// the reflection of the sky and the sun is added on top, stronger at grazing angles.
@fragment
fn fs_glass(in: PaneOutput, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let n = pane_normal(in.world_position);
    let p = in.pane.xy;
    let code = floor(in.pane.z + 0.01);
    let seed = fract(in.pane.z + 0.01);
    let pixel = max(length(fwidth(p)) * 0.7, 0.0005);
    let to_light = normalize(u.light_dir.xyz);
    let diffuse = max(dot(n, to_light), 0.0);
    var shadow = 1.0;
    if (SHADOWS) {
        shadow = shadow_factor(in.world_position, n);
    }
    let light = u.params.x + diffuse * shadow;

    let view = normalize(u.eye.xyz - in.world_position);
    let mirrored = reflect(-view, n);
    let sky = mix(SKY_HORIZON, SKY_ZENITH, clamp(mirrored.y, 0.0, 1.0));
    let seen = mix(GROUND_SEEN, sky, smoothstep(-0.1, 0.1, mirrored.y));
    // Schlick's approximation. A pane seen from inside mirrors little of the outdoors.
    let strength = select(0.25, 1.0, front);
    let fresnel = (0.04 + 0.96 * pow(1.0 - clamp(dot(n, view), 0.0, 1.0), 5.0)) * strength;
    let glint = pow(max(dot(mirrored, to_light), 0.0), 300.0) * shadow * strength;

    var tint = in.colour.rgb * light;
    var opacity = GLASS_OPACITY;
    var cover = 0.0;
    if (code < 0.5) {
        // Hazed around the hit, with bright cracks.
        let haze = 0.08 + 0.22 * (1.0 - smoothstep(0.0, 0.35, length(p)));
        tint = mix(in.colour.rgb, vec3<f32>(0.45, 0.52, 0.56), haze) * light;
        opacity += haze;
        cover = crack_lines(p, seed, pixel);
    }
    var colour = tint * opacity * (1.0 - fresnel) + seen * fresnel + vec3<f32>(glint);
    var alpha = 1.0 - (1.0 - opacity) * (1.0 - fresnel);
    let crack = vec3<f32>(0.82, 0.88, 0.9) * (0.55 + 0.45 * light);
    colour = mix(colour, crack, cover);
    alpha = mix(alpha, 1.0, cover);
    return vec4<f32>(colour, alpha);
}

// A broken lamp: a dark hollow with jagged remains of its lens.
@fragment
fn fs_lamp(in: PaneOutput) -> @location(0) vec4<f32> {
    let n = pane_normal(in.world_position);
    let p = in.pane.xy;
    let code = floor(in.pane.z + 0.01);
    let seed = fract(in.pane.z + 0.01);
    let diffuse = max(dot(n, normalize(u.light_dir.xyz)), 0.0);
    var shadow = 1.0;
    if (SHADOWS) {
        shadow = shadow_factor(in.world_position, n);
    }
    let light = u.params.x + diffuse * shadow;
    let lens = select(u.taillight.rgb, u.headlight.rgb, code < 1.5);
    let cell = cells(p * 24.0 + seed * 100.0);
    var colour = vec3<f32>(0.035, 0.035, 0.04) * light * (0.5 + cell.y);
    if (cell.y > 0.62) {
        colour = lens * light;
        if (cell.x < 0.12) {
            colour = mix(colour, vec3<f32>(0.8, 0.85, 0.88), 0.6);
        }
    }
    return vec4<f32>(colour, 1.0);
}
