// The screen effects (`ScreenEffect`): one pass over the finished picture of the scene, before
// the UI. It runs only while an effect is on. It stands alone: `scene.wgsl` is not joined to it.
//
// The middle of the picture is a fixed point of every effect, so what a crosshair there points
// at is what the camera looks at.

struct Look {
    // x: width over height; y: the tangent of half the vertical field of view; z: the number of
    // the pattern of the grain.
    view: vec4<f32>,
    // The strengths of the wide lens, the vignette, the grain and the fringes.
    lens: vec4<f32>,
    // x: the factor of the exposure; y: that of the contrast; z: how much colour goes; w: above 0
    // if the picture smears.
    colour: vec4<f32>,
    // xyz: how far the camera turned while the picture was taken, in radians about the right,
    // the up and the back of the picture.
    turn: vec4<f32>,
}

@group(0) @binding(0) var<uniform> look: Look;
@group(0) @binding(1) var picture: texture_2d<f32>;
@group(0) @binding(2) var picture_sampler: sampler;

// At full strength.
const BEND: f32 = 0.6;
const FRINGE: f32 = 0.012;
const GRAIN: f32 = 0.22;
const VIGNETTE: f32 = 0.95;
// Samples along the way of a smeared point, besides the one in its middle.
const SMEAR_SAMPLES: i32 = 4;

struct PostOutput {
    @builtin(position) position: vec4<f32>,
    // -1 to 1 to the right and up.
    @location(0) place: vec2<f32>,
}

// One triangle over the whole picture.
@vertex
fn vs_post(@builtin(vertex_index) index: u32) -> PostOutput {
    let place = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u)) * 2.0 - 1.0;
    var out: PostOutput;
    out.position = vec4<f32>(place, 0.0, 1.0);
    out.place = place;
    return out;
}

fn seen_at(place: vec2<f32>) -> vec3<f32> {
    let uv = vec2<f32>(0.5 + 0.5 * place.x, 0.5 - 0.5 * place.y);
    return textureSampleLevel(picture, picture_sampler, uv, 0.0).rgb;
}

// Three numbers from -0.5 to 0.5 for a pixel, other ones for each pattern.
fn noise(pixel: vec2<u32>, pattern: u32) -> vec3<f32> {
    var h = pixel.x * 1597334677u ^ pixel.y * 3812015801u ^ pattern * 2654435769u;
    h = (h ^ (h >> 15u)) * 2246822519u;
    h = (h ^ (h >> 13u)) * 3266489917u;
    h = h ^ (h >> 16u);
    let parts = vec3<u32>(h, h >> 10u, h >> 20u) & vec3<u32>(1023u);
    return vec3<f32>(parts) / 1023.0 - 0.5;
}

// How far a point of the picture that stands still in the world moved over it while the camera
// turned.
fn smeared(place: vec2<f32>) -> vec2<f32> {
    let size = vec2<f32>(look.view.x * look.view.y, look.view.y);
    let ray = vec3<f32>(place * size, -1.0);
    let moved = cross(ray, look.turn.xyz);
    return (moved.xy + ray.xy * moved.z) / size;
}

@fragment
fn fs_post(in: PostOutput) -> @location(0) vec4<f32> {
    let aspect = look.view.x;
    let round = vec2<f32>(in.place.x * aspect, in.place.y);
    // The square of the distance from the middle, 1 in the corners.
    let far = dot(round, round) / (aspect * aspect + 1.0);

    // The corners stay in the corners, so nothing from outside the picture is needed.
    let bend = BEND * look.lens.x;
    let place = in.place * ((1.0 + bend * far) / (1.0 + bend));

    let random = noise(vec2<u32>(in.position.xy), u32(look.view.z));
    var colour = seen_at(place);
    if look.lens.w > 0.0 {
        let fringe = FRINGE * look.lens.w * far;
        colour.r = seen_at(place * (1.0 - fringe)).r;
        colour.b = seen_at(place * (1.0 + fringe)).b;
    }
    if look.colour.w > 0.0 {
        let way = smeared(place);
        for (var i = 0; i < SMEAR_SAMPLES; i++) {
            // To both sides alike. The noise hides that there are few samples.
            let along = (f32(i) + 0.5 + random.x) / f32(SMEAR_SAMPLES) - 0.5;
            colour += seen_at(place + way * along);
        }
        colour /= f32(SMEAR_SAMPLES + 1);
    }

    colour *= look.colour.x;
    let grey = dot(colour, vec3<f32>(0.2126, 0.7152, 0.0722));
    colour = mix(colour, vec3<f32>(grey), look.colour.z);
    // The rest about as the eye sees it: steps of the root look alike.
    var shown = sqrt(max(colour, vec3<f32>(0.0)));
    shown = (shown - 0.5) * look.colour.y + 0.5;
    let rough = mix(vec3<f32>(random.x), random, 0.35);
    shown += rough * GRAIN * look.lens.z * (1.0 - 0.6 * clamp(shown.g, 0.0, 1.0));
    shown *= 1.0 - VIGNETTE * look.lens.y * smoothstep(0.12, 1.05, far);
    shown = clamp(shown, vec3<f32>(0.0), vec3<f32>(1.0));
    return vec4<f32>(shown * shown, 1.0);
}
