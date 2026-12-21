// Shader of the car scene (spec section 3.12): meshes with their own model matrix,
// colour and material, lit by the sun and by a sky and ground hemisphere, with sun
// shadows from two shadow maps (a sharp one around the car, a wide one for the rest)
// rendered by `vs_shadow` and `vs_shadow_far`, and a sky gradient behind everything.

// The shade on the ground under one car.
struct ContactShade {
    // xy: the car's centre (x, z); zw: its heading (x, z).
    place: vec4<f32>,
    // x: how much of the sky the car hides from the ground below it.
    strength: vec4<f32>,
}

// Room for this many shades under cars: `MAX_CARS` in `car.rs`.
const MAX_CARS: u32 = 4u;

struct Uniforms {
    view_proj: mat4x4<f32>,
    inverse_view_proj: mat4x4<f32>,
    // Orthographic view-projections of the light: around the car, and the wide one.
    light_near: mat4x4<f32>,
    light_far: mat4x4<f32>,
    // xyz: direction pointing from the surface towards the sun.
    light_dir: vec4<f32>,
    // x, y: normal offset (m) and depth bias of the near map; z, w: of the far one.
    shadow: vec4<f32>,
    // xyz: camera position.
    eye: vec4<f32>,
    // rgb: colours of the lamps, for their remains.
    headlight: vec4<f32>,
    taillight: vec4<f32>,
    // x: how many entries of `contact` are in use, one per car.
    contact_count: vec4<f32>,
    contact: array<ContactShade, MAX_CARS>,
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

// One per mesh instance. The model matrix is rotation and translation only, except for
// debris.
struct InstanceInput {
    @location(2) model_0: vec4<f32>,
    @location(3) model_1: vec4<f32>,
    @location(4) model_2: vec4<f32>,
    @location(5) model_3: vec4<f32>,
    // rgb: colour; a: above 0 the checker cell size in metres of the matte ground,
    // otherwise one of the material codes below (as in `car_renderer.rs`).
    @location(6) colour: vec4<f32>,
}

const MATTE: f32 = 0.0;
// Drawn as it is, without light (sparks).
const GLOW: f32 = -1.0;
const PAINT: f32 = -2.0;
const CHROME: f32 = -3.0;
const LENS: f32 = -4.0;
const METAL: f32 = -5.0;
// Unpainted dark sheet metal.
const DARK_METAL: f32 = -6.0;

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) world_normal: vec3<f32>,
    @location(1) world_position: vec3<f32>,
    // The same at all corners; flat, so that the material codes arrive exactly.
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

// Colour of the inner side of the car's sheet metal, glass and parts.
const INSIDE: vec3<f32> = vec3<f32>(0.075, 0.072, 0.07);

// 0 with the sun at the horizon, 1 from about 30 degrees up.
fn daylight() -> f32 {
    return smoothstep(0.02, 0.55, normalize(u.light_dir.xyz).y);
}

// A low sun is warmer.
fn sun_colour() -> vec3<f32> {
    return mix(vec3<f32>(1.0, 0.52, 0.24), vec3<f32>(0.92, 0.87, 0.80), daylight());
}

fn horizon_colour() -> vec3<f32> {
    return mix(vec3<f32>(0.62, 0.40, 0.30), vec3<f32>(0.50, 0.61, 0.76), daylight());
}

fn sky_above(height: f32) -> vec3<f32> {
    let zenith = mix(vec3<f32>(0.09, 0.14, 0.32), vec3<f32>(0.15, 0.29, 0.60), daylight());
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
    return mix(ground, sky, n.y * 0.5 + 0.5);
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
// outside both maps are lit. The near map covers the whole shadow of the car at any sun
// elevation, because a shadow lies along the light.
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

// Share of the sky that stays visible from a point of the ground next to the cars: what
// each car leaves of it, multiplied.
fn under_car(world: vec3<f32>) -> f32 {
    var open = 1.0;
    let count = min(u32(u.contact_count.x), MAX_CARS);
    for (var i = 0u; i < count; i += 1u) {
        let car = u.contact[i].place;
        let offset = world.xz - car.xy;
        let local = vec2<f32>(dot(offset, car.zw), dot(offset, vec2<f32>(-car.w, car.z)));
        let outside = length(max(abs(local) - vec2<f32>(1.75, 0.4), vec2<f32>(0.0))) - 0.5;
        open *= 1.0 - u.contact[i].strength.x * (1.0 - smoothstep(-0.5, 0.35, outside));
    }
    return open;
}

@fragment
fn fs_main(in: VertexOutput, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    return lit(in, front, vec2<f32>(0.0), vec3<f32>(0.0));
}

// Colours of worn paint: the primer under it and the bare sheet metal.
const PRIMER: vec3<f32> = vec3<f32>(0.1, 0.1, 0.11);
const BARE_METAL: vec3<f32> = vec3<f32>(0.62, 0.63, 0.65);

// The colour of a point of a mesh. `rise`: how much a crease raises the surface from this
// pixel to the next one across and down the screen (m). `finish`: on paint, how much of the
// pixel is scuffed, primer and bare metal (`paint_wear`).
fn lit(in: VertexOutput, front: bool, rise: vec2<f32>, finish: vec3<f32>) -> vec4<f32> {
    var material = min(in.colour.a, MATTE);
    if (material == GLOW) {
        return vec4<f32>(in.colour.rgb, 1.0);
    }
    var albedo = in.colour.rgb;
    var open = 1.0;
    if (in.colour.a > 0.0) {
        // Darken every other square, so that motion over the ground is visible.
        let cell = floor(in.world_position.xz / in.colour.a);
        if (fract((cell.x + cell.y) * 0.5) > 0.25) {
            albedo *= 0.7;
        }
        open = under_car(in.world_position);
    }
    // A back face is the inside of the car; it is lit on the side that is seen.
    let flat_normal = face_normal(in.world_position);
    var n = unit_or(in.world_normal * select(-1.0, 1.0, front), flat_normal);
    // Tilt the normal as the raised surface would (the surface gradient from the screen
    // derivatives of the position and of the height).
    let across = dpdx(in.world_position);
    let down = dpdy(in.world_position);
    if (front && any(rise != vec2<f32>(0.0))) {
        let r1 = cross(down, n);
        let r2 = cross(n, across);
        let det = dot(across, r1);
        n = unit_or(abs(det) * n - sign(det) * (rise.x * r1 + rise.y * r2), n);
    }
    if (!front) {
        albedo = INSIDE;
        material = DARK_METAL;
    }

    // Highlight strength and sharpness, mirroring head on and at grazing angles.
    var highlight = 0.02;
    var sharpness = 12.0;
    var mirror = vec2<f32>(0.0, 0.0);
    var mirror_tint = vec3<f32>(1.0);
    if (material == PAINT) {
        highlight = 0.7;
        sharpness = 220.0;
        mirror = vec2<f32>(0.03, 0.35);
    } else if (material == CHROME) {
        highlight = 1.5;
        sharpness = 300.0;
        mirror = vec2<f32>(0.75, 1.0);
        mirror_tint = in.colour.rgb;
        albedo *= 0.2;
    } else if (material == LENS) {
        highlight = 0.8;
        sharpness = 250.0;
        mirror = vec2<f32>(0.08, 0.6);
    } else if (material == METAL) {
        highlight = 0.5;
        sharpness = 50.0;
        mirror = vec2<f32>(0.3, 0.6);
        mirror_tint = in.colour.rgb;
        albedo *= 0.7;
    } else if (material == DARK_METAL) {
        highlight = 0.25;
        sharpness = 24.0;
        mirror = vec2<f32>(0.08, 0.2);
    }
    if (material == PAINT && any(finish > vec3<f32>(0.0))) {
        // A scuffed clear coat is lighter, paler and dull.
        let grey = dot(albedo, vec3<f32>(0.299, 0.587, 0.114));
        let pale = mix(albedo, vec3<f32>(grey), 0.35) * 0.7 + vec3<f32>(0.17);
        albedo = mix(albedo, pale, finish.x);
        highlight *= 1.0 - 0.7 * finish.x;
        sharpness = mix(sharpness, 35.0, finish.x);
        mirror *= 1.0 - 0.8 * finish.x;
        albedo = mix(albedo, PRIMER, finish.y);
        highlight *= 1.0 - finish.y;
        mirror *= 1.0 - 0.7 * finish.y;
        albedo = mix(albedo, BARE_METAL * 0.42, finish.z);
        highlight = mix(highlight, 0.6, finish.z);
        sharpness = mix(sharpness, 45.0, finish.z);
        mirror = mix(mirror, vec2<f32>(0.18, 0.5), finish.z);
        mirror_tint = mix(mirror_tint, BARE_METAL, finish.z);
    }

    let to_light = normalize(u.light_dir.xyz);
    let view = normalize(u.eye.xyz - in.world_position);
    let diffuse = max(dot(n, to_light), 0.0);
    var shadow = 1.0;
    if (SHADOWS) {
        shadow = shadow_factor(in.world_position, flat_normal);
    }
    let sun = sun_colour() * shadow;
    let facing = clamp(dot(n, view), 0.0, 1.0);
    let fresnel = mirror.x + (mirror.y - mirror.x) * pow(1.0 - facing, 5.0);
    let halfway = normalize(to_light + view);
    let glint = highlight * pow(max(dot(n, halfway), 0.0), sharpness) * min(diffuse * 5.0, 1.0);
    var colour = albedo * (ambient(n) * open + sun * diffuse) * (1.0 - fresnel)
        + surroundings(reflect(-view, n)) * mirror_tint * fresnel + sun * glint;
    // The far ground fades into the horizon.
    let distance = length(u.eye.xyz - in.world_position);
    colour = mix(colour, horizon_colour(), 1.0 - exp(-max(distance - 40.0, 0.0) / 220.0));
    return vec4<f32>(shoulder(colour), 1.0);
}

// The ridges of the folded sides of the car (`side_crease.rs`), whose sharp edges are
// drawn here, pixel by pixel, from the undamaged position of the paint, so that they do
// not depend on the body's triangles. A place on a side is (x, y) of the car.
struct Ridge {
    // xy: start; zw: bend.
    a: vec4<f32>,
    // xy: end; z: height (m); w: side, -1 left, 1 right.
    b: vec4<f32>,
    // xy: how far it reaches to each side (m); z: how far it is folded, up to 1.
    c: vec4<f32>,
}

struct Creases {
    // x: how many ridges there are.
    count: vec4<f32>,
    ridges: array<Ridge, 48>,
}

@group(2) @binding(0) var<uniform> creases: Creases;

// The paint damage of each body point, two words (`paint_damage.rs`, `PaintDamage::pack`):
// scuff, scratch and chip in 10, 11 and 11 bits, each a share of `MAX_WEAR`; then the
// direction across the scratches, octahedral, as two 16-bit signed normalized values.
@group(2) @binding(1) var<storage, read> wear: array<vec2<u32>>;
const MAX_WEAR: f32 = 2.0;

struct PaintOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) world_normal: vec3<f32>,
    @location(1) world_position: vec3<f32>,
    @location(2) @interpolate(flat) colour: vec4<f32>,
    @location(3) rest: vec3<f32>,
    // Scuff, scratch and chip.
    @location(4) wear: vec3<f32>,
    // Across the scratch lines, in the car frame, of any length; zero without scratches.
    @location(5) across: vec3<f32>,
}

// `rest`: the undamaged position (xyz) and the index of the body point (w).
@vertex
fn vs_paint(in: VertexInput, inst: InstanceInput, @location(7) rest: vec4<f32>) -> PaintOutput {
    let out = placed(in, inst);
    var amounts = vec3<f32>(0.0);
    var across = vec3<f32>(0.0);
    let index = u32(max(rest.w, 0.0) + 0.5);
    if (index < arrayLength(&wear)) {
        let words = wear[index];
        amounts = vec3<f32>(
            f32(words.x & 1023u) / 1023.0,
            f32((words.x >> 10u) & 2047u) / 2047.0,
            f32(words.x >> 21u) / 2047.0,
        ) * MAX_WEAR;
        let e = unpack2x16snorm(words.y);
        across = vec3<f32>(e, 1.0 - abs(e.x) - abs(e.y));
        let fold = max(-across.z, 0.0);
        across.x += select(fold, -fold, across.x >= 0.0);
        across.y += select(fold, -fold, across.y >= 0.0);
        // Without scratches it means nothing.
        across *= min(amounts.y * 50.0, 1.0);
    }
    return PaintOutput(
        out.clip_position,
        out.world_normal,
        out.world_position,
        out.colour,
        rest.xyz,
        amounts,
        across,
    );
}

fn hash3(p: vec3<f32>) -> f32 {
    var q = fract(p * 0.1031);
    q += dot(q, q.zyx + 31.32);
    return fract((q.x + q.y) * q.z);
}

// Smooth noise in [0, 1] with features about 1 apart.
fn value_noise(p: vec3<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let s = f * f * (3.0 - 2.0 * f);
    let a = mix(hash3(i), hash3(i + vec3<f32>(1.0, 0.0, 0.0)), s.x);
    let b = mix(hash3(i + vec3<f32>(0.0, 1.0, 0.0)), hash3(i + vec3<f32>(1.0, 1.0, 0.0)), s.x);
    let c = mix(hash3(i + vec3<f32>(0.0, 0.0, 1.0)), hash3(i + vec3<f32>(1.0, 0.0, 1.0)), s.x);
    let d = mix(hash3(i + vec3<f32>(0.0, 1.0, 1.0)), hash3(i + vec3<f32>(1.0, 1.0, 1.0)), s.x);
    return mix(mix(a, b, s.y), mix(c, d, s.y), s.z);
}

// Any fixed direction: the scratches of the second and third family are turned a little
// about the axis across it, so that they cross the first at small angles.
const SCRATCH_TILT: vec3<f32> = vec3<f32>(0.48, 0.36, 0.8);

// Across each of the three families of scratch lines: the planes across these vectors cut
// the surface along the slide, whatever its curvature.
fn scratch_axes(across: vec3<f32>) -> mat3x3<f32> {
    let first = unit_or(across, vec3<f32>(0.0, 1.0, 0.0));
    let turn = cross(first, SCRATCH_TILT);
    return mat3x3<f32>(first, unit_or(first + 0.14 * turn, first), unit_or(first - 0.09 * turn, first));
}

// One family of scratch lines at `v` (m across them; `width` is a pixel there): in bands of
// its own spacing, a share `density` of the bands has a line, of its own width and place,
// broken into runs by `runs`.
fn scratch_line(v: f32, pixel: f32, family: f32, density: f32, runs: vec2<f32>) -> f32 {
    let spacing = 0.009 + 0.005 * family;
    let q = v / spacing;
    let band = floor(q);
    let seed = vec2<f32>(band, family * 37.0);
    let pick = hash(seed);
    if (pick > density) {
        return 0.0;
    }
    let place = 0.2 + 0.6 * hash(seed + vec2<f32>(0.37, 11.0));
    let kind = hash(seed + vec2<f32>(5.1, 3.7));
    let width = mix(0.0006, 0.003, kind * kind);
    let on = smoothstep(0.38, 0.46, mix(runs.x, runs.y, kind) + 0.25 * (density - pick));
    return line_cover(abs(q - band - place) * spacing, width, max(pixel, 1.0e-5)) * on;
}

// How much of a pixel of paint at the undamaged position `p` is scuffed, primer and bare
// metal, for the amounts of scuff, scratch and chip there. `lines` are the coordinates
// across the three scratch families (`scratch_axes`) and `widths` a pixel in them;
// `rest_x` and `rest_y` are the screen derivatives of `p`.
fn paint_wear(
    p: vec3<f32>,
    amounts: vec3<f32>,
    across: vec3<f32>,
    lines: vec3<f32>,
    widths: vec3<f32>,
    rest_x: vec3<f32>,
    rest_y: vec3<f32>,
) -> vec3<f32> {
    let scuff = amounts.x;
    let scratch = amounts.y;
    let chip = amounts.z;
    if (scuff + scratch + chip < 0.004) {
        return vec3<f32>(0.0);
    }
    let pixel = max(max(length(rest_x), length(rest_y)), 1.0e-4);
    // A fine haze of small patches, drawn out into streaks along the slide where it
    // scratched.
    let streaks = across * dot(p, across) * (160.0 * min(scratch, 1.0));
    let patches = 0.6 * value_noise(p * 14.0 + streaks) + 0.4 * value_noise(p * 70.0 + streaks);
    var dull = smoothstep(0.66, 0.86, patches + 0.4 * min(scuff, 1.2))
        * min(0.12 + 0.45 * scuff, 0.7);
    var metal = 0.0;
    if (scratch > 0.01) {
        // The lines spread where the surface turns along the planes that cut them.
        let normal = unit_or(cross(rest_x, rest_y), across);
        let slant = 1.0 - smoothstep(0.75, 0.95, abs(dot(normal, across)));
        let runs = vec2<f32>(value_noise(p * 6.0), value_noise(p * 6.0 + 19.7));
        let density = min(scratch * 0.6, 0.9);
        var cover = 0.0;
        for (var family = 0; family < 3; family += 1) {
            let line = scratch_line(lines[family], widths[family], f32(family), density, runs);
            cover = max(cover, line);
        }
        cover *= slant;
        dull = max(dull, cover * 0.95);
        // Deep ones go through to the metal.
        metal = cover * smoothstep(1.0, 1.6, scratch);
    }
    var primer = 0.0;
    if (chip > 0.02) {
        // Flakes with ragged but clean edges, more and larger the more it chipped, each
        // with a thin rim of primer.
        let flakes = 0.55 * value_noise(p * 20.0) + 0.3 * value_noise(p * 50.0 + 7.3)
            + 0.15 * value_noise(p * 110.0 + 3.1);
        let soft = pixel * 22.0 + 0.003;
        let edge = 0.8 - 0.17 * min(chip, 1.6);
        let bare = smoothstep(edge + 0.05 - soft, edge + 0.05 + soft, flakes);
        let rim = smoothstep(edge - soft, edge + soft, flakes);
        metal = max(metal, bare);
        primer = max(rim - bare, 0.0);
    }
    return vec3<f32>(dull, primer, metal);
}

// Slope of the two flanks of a fully folded ridge as drawn; the wider flank is gentler.
const CREASE_SLOPE: f32 = 0.9;
// The share of a ridge's reach over which its edge is drawn.
const CREASE_REACH: f32 = 0.75;

// The gradient over (x, y) of the height that the sharp edges add at `p` on the side
// `side`; `pixel` is the size of a pixel there (m). Where ridges meet, the one that stands
// higher counts, so that they cross in edges too.
fn crease_gradient(p: vec2<f32>, side: f32, pixel: f32) -> vec2<f32> {
    var best = 0.0;
    var gradient = vec2<f32>(0.0);
    let count = u32(creases.count.x);
    for (var i = 0u; i < count; i += 1u) {
        let ridge = creases.ridges[i];
        if (ridge.b.w != side) {
            continue;
        }
        let start = ridge.a.xy;
        let bend = ridge.a.zw;
        let end = ridge.b.xy;
        let first = length(bend - start);
        let whole = first + length(end - bend);
        var origin = start;
        var along = bend - start;
        var before = 0.0;
        var t = clamp(dot(p - origin, along) / dot(along, along), 0.0, 1.0);
        var offset = p - origin - along * t;
        let other = end - bend;
        let other_t = clamp(dot(p - bend, other) / dot(other, other), 0.0, 1.0);
        let other_offset = p - bend - other * other_t;
        if (dot(other_offset, other_offset) < dot(offset, offset)) {
            along = other;
            before = first;
            t = other_t;
            offset = other_offset;
        }
        let beside = length(offset);
        let flank = along.x * offset.y - along.y * offset.x < 0.0;
        let place = (before + length(along) * t) / whole;
        // A fold runs out to a point: it narrows along its way.
        let taper = CREASE_REACH * (1.0 - 0.65 * place);
        let width = taper * select(ridge.c.x, ridge.c.y, flank);
        let narrow = taper * min(ridge.c.x, ridge.c.y);
        // Beside the flank lies a shallow hollow, as next to a real fold.
        if (beside >= 2.0 * width) {
            continue;
        }
        let ends = smoothstep(0.0, 0.1, place) * smoothstep(0.0, 0.35, 1.0 - place);
        let rank = ridge.b.z * ridge.c.z * ends * (1.0 - beside / (2.0 * width));
        if (rank <= best) {
            continue;
        }
        best = rank;
        // How fast the height falls with the distance from the top: at once beside it, the
        // only sharp edge, and less and less towards the foot.
        var fall = smoothstep(0.0, max(0.004, pixel), beside)
            * (1.0 - smoothstep(0.15 * width, 1.25 * width, beside));
        fall -= 0.25 * smoothstep(0.8 * width, 1.3 * width, beside)
            * (1.0 - smoothstep(1.3 * width, 2.0 * width, beside));
        let steepness = CREASE_SLOPE * narrow / width * ridge.c.z * ends;
        gradient = -offset / max(beside, 1.0e-5) * fall * steepness;
    }
    return gradient;
}

@fragment
fn fs_paint(in: PaintOutput, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let across = dpdx(in.rest.xy);
    let down = dpdy(in.rest.xy);
    // Derivatives for the paint damage, here outside any branch.
    let rest_x = dpdx(in.rest);
    let rest_y = dpdy(in.rest);
    let axes = scratch_axes(in.across);
    let lines = vec3<f32>(dot(in.rest, axes[0]), dot(in.rest, axes[1]), dot(in.rest, axes[2]));
    let widths = fwidth(lines);
    var rise = vec2<f32>(0.0);
    // Only the outer skin of the sides; the sill and the belt line hold (as in
    // `side_crease.rs`).
    if (abs(in.rest.z) > 0.7 && creases.count.x > 0.0) {
        let held = smoothstep(-0.4, -0.3, in.rest.y) * (1.0 - smoothstep(0.07, 0.15, in.rest.y));
        if (held > 0.0) {
            let pixel = max(length(across), length(down));
            let gradient = crease_gradient(in.rest.xy, sign(in.rest.z), pixel) * held;
            rise = vec2<f32>(dot(gradient, across), dot(gradient, down));
        }
    }
    var finish = vec3<f32>(0.0);
    if (front) {
        finish = paint_wear(in.rest, in.wear, axes[0], lines, widths, rest_x, rest_y);
    }
    let plain = VertexOutput(in.clip_position, in.world_normal, in.world_position, in.colour);
    return lit(plain, front, rise, finish);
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
    return vec4<f32>(shoulder(sky_above(direction.y) + sun), 1.0);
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
    // Smooth normal of a window; zero for a broken lamp.
    @location(3) normal: vec3<f32>,
}

fn pane_vertex(in: VertexInput, inst: InstanceInput) -> PaneOutput {
    var out: PaneOutput;
    let world = model_matrix(inst) * vec4<f32>(in.position, 1.0);
    out.clip_position = u.view_proj * world;
    out.pane = in.normal;
    out.world_position = world.xyz;
    out.colour = inst.colour;
    return out;
}

@vertex
fn vs_pane(in: VertexInput, inst: InstanceInput) -> PaneOutput {
    return pane_vertex(in, inst);
}

// Windows carry their smooth normal as well.
@vertex
fn vs_glass(in: VertexInput, inst: InstanceInput, @location(7) normal: vec3<f32>) -> PaneOutput {
    var out = pane_vertex(in, inst);
    out.normal = (model_matrix(inst) * vec4<f32>(normal, 0.0)).xyz;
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

// Share of the light behind that clear glass keeps back, seen head on.
const GLASS_OPACITY: f32 = 0.3;
// Windows, blended with premultiplied alpha: the tint covers part of what is behind, and
// the reflection of the sky and the sun is added on top, stronger at grazing angles.
@fragment
fn fs_glass(in: PaneOutput, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    // Turned towards the camera.
    let flat_normal = face_normal(in.world_position);
    let n = unit_or(in.normal * select(-1.0, 1.0, front), flat_normal);
    let p = in.pane.xy;
    let code = floor(in.pane.z + 0.01);
    let seed = fract(in.pane.z + 0.01);
    let pixel = max(length(fwidth(p)) * 0.7, 0.0005);
    let to_light = normalize(u.light_dir.xyz);
    let diffuse = max(dot(n, to_light), 0.0);
    var shadow = 1.0;
    if (SHADOWS) {
        shadow = shadow_factor(in.world_position, flat_normal);
    }
    let light = ambient(n) + sun_colour() * diffuse * shadow;

    let view = normalize(u.eye.xyz - in.world_position);
    let mirrored = reflect(-view, n);
    let seen = surroundings(mirrored);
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
    var colour = tint * opacity * (1.0 - fresnel) + seen * fresnel + sun_colour() * glint;
    var alpha = 1.0 - (1.0 - opacity) * (1.0 - fresnel);
    let crack = vec3<f32>(0.82, 0.88, 0.9) * (vec3<f32>(0.5) + 0.45 * light);
    colour = mix(colour, crack, cover);
    alpha = mix(alpha, 1.0, cover);
    return vec4<f32>(min(colour, vec3<f32>(1.0)), alpha);
}

// A broken lamp: a dark hollow with jagged remains of its lens.
@fragment
fn fs_lamp(in: PaneOutput) -> @location(0) vec4<f32> {
    let n = face_normal(in.world_position);
    let p = in.pane.xy;
    let code = floor(in.pane.z + 0.01);
    let seed = fract(in.pane.z + 0.01);
    let diffuse = max(dot(n, normalize(u.light_dir.xyz)), 0.0);
    var shadow = 1.0;
    if (SHADOWS) {
        shadow = shadow_factor(in.world_position, n);
    }
    let light = ambient(n) + sun_colour() * diffuse * shadow;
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
