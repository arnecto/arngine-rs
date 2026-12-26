// The skinned models of a level (`render/skinning.rs`), joined after `scene.wgsl`, `model.wgsl`
// and the file with their poses, `skinned_storage.wgsl` or `skinned_uniform.wgsl`: each vertex
// is carried by up to four bones, and is then a vertex of a model as any other. Their
// fragments are those of `fs_model`.

struct Influence {
    @location(8) joints: vec4<u32>,
    // They add up to 1.
    @location(9) weights: vec4<f32>,
}

fn weighed(rows: vec4<u32>, weights: vec4<f32>) -> vec4<f32> {
    return poses.rows[rows.x] * weights.x + poses.rows[rows.y] * weights.y
        + poses.rows[rows.z] * weights.z + poses.rows[rows.w] * weights.w;
}

// The vertex of the model `instance` of this draw, where its bones carry it. As with the size
// of a whole model, a normal is right for bones that keep their shape or grow evenly.
fn bent(in: VertexInput, influence: Influence, instance: u32) -> VertexInput {
    let joints = u32(poses.header.x + 0.5);
    let rows = 3u * (vec4<u32>(instance * joints) + influence.joints);
    let x = weighed(rows, influence.weights);
    let y = weighed(rows + 1u, influence.weights);
    let z = weighed(rows + 2u, influence.weights);
    let place = vec4<f32>(in.position, 1.0);
    var out: VertexInput;
    out.position = vec3<f32>(dot(x, place), dot(y, place), dot(z, place));
    out.normal = vec3<f32>(dot(x.xyz, in.normal), dot(y.xyz, in.normal), dot(z.xyz, in.normal));
    return out;
}

@vertex
fn vs_skinned(
    in: VertexInput,
    inst: InstanceInput,
    @location(7) uv: vec2<f32>,
    influence: Influence,
    @builtin(instance_index) instance: u32,
) -> ModelOutput {
    return model_vertex(bent(in, influence, instance), inst, uv);
}

@vertex
fn vs_skinned_shadow(
    in: VertexInput,
    inst: InstanceInput,
    influence: Influence,
    @builtin(instance_index) instance: u32,
) -> @builtin(position) vec4<f32> {
    let place = vec4<f32>(bent(in, influence, instance).position, 1.0);
    return u.light_near * model_matrix(inst) * place;
}

@vertex
fn vs_skinned_shadow_far(
    in: VertexInput,
    inst: InstanceInput,
    influence: Influence,
    @builtin(instance_index) instance: u32,
) -> @builtin(position) vec4<f32> {
    let place = vec4<f32>(bent(in, influence, instance).position, 1.0);
    return u.light_far * model_matrix(inst) * place;
}
