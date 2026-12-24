// The particles of the engine's effects, joined after `scene.wgsl`. Sparks and shards are
// meshes drawn with `vs_main` of the scene shader; dust is a soft disc that faces the camera.
// Every instance has its colour in `colour`; for the meshes an alpha above 1 marks a part
// that glows and takes no light.

@fragment
fn fs_particle(in: VertexOutput) -> @location(0) vec4<f32> {
    let flat_normal = face_normal(in.world_position);
    // Both are computed for every pixel, as the derivatives in `face_normal` ask for.
    let shaded = lit(in.world_position, flat_normal, flat_normal, 1.0, matte(in.colour.rgb));
    if (in.colour.a > 1.5) {
        return vec4<f32>(fogged(shoulder(in.colour.rgb), in.world_position), 1.0);
    }
    return shaded;
}

struct DustOutput {
    @builtin(position) clip_position: vec4<f32>,
    // From -1 to 1 across the disc.
    @location(0) across: vec2<f32>,
    @location(1) world_position: vec3<f32>,
    @location(2) @interpolate(flat) colour: vec4<f32>,
}

// The mesh is a square from -1 to 1; the instance matrix gives the centre and, as the length
// of its first column, the radius.
@vertex
fn vs_dust(in: VertexInput, inst: InstanceInput) -> DustOutput {
    let centre = inst.model_3.xyz;
    let radius = length(inst.model_0.xyz);
    let towards = unit_or(u.eye.xyz - centre, vec3<f32>(0.0, 0.0, 1.0));
    let right = unit_or(cross(vec3<f32>(0.0, 1.0, 0.0), towards), vec3<f32>(1.0, 0.0, 0.0));
    let up = cross(towards, right);
    let world = centre + (right * in.position.x + up * in.position.y) * radius;
    var out: DustOutput;
    out.clip_position = u.view_proj * vec4<f32>(world, 1.0);
    out.across = in.position.xy;
    out.world_position = world;
    out.colour = inst.colour;
    return out;
}

@fragment
fn fs_dust(in: DustOutput) -> @location(0) vec4<f32> {
    let up = vec3<f32>(0.0, 1.0, 0.0);
    let shaded = lit(in.world_position, up, up, 1.0, matte(in.colour.rgb));
    let alpha = in.colour.a * (1.0 - smoothstep(0.35, 1.0, length(in.across)));
    // Premultiplied.
    return vec4<f32>(shaded.rgb * alpha, alpha);
}
