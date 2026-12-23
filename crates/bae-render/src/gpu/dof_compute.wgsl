// Compute entry points of dof.wgsl (appended to it, with STORAGE_FORMAT the
// working format): the same functions as the fragment passes, at the same
// texel centres, stored instead of drawn. Every texel of the target is
// written, as the full-screen triangle does.

@group(0) @binding(4) var t_out: texture_storage_2d<STORAGE_FORMAT, write>;

fn texel(id: vec3<u32>) -> vec2<f32> {
    return vec2<f32>(id.xy) + 0.5;
}

@compute @workgroup_size(8, 8)
fn cs_down(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= textureDimensions(t_out)) {
        return;
    }
    textureStore(t_out, id.xy, down(texel(id)));
}

@compute @workgroup_size(8, 8)
fn cs_gather(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= textureDimensions(t_out)) {
        return;
    }
    textureStore(t_out, id.xy, gather_at(texel(id)));
}

@compute @workgroup_size(8, 8)
fn cs_resolve(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= textureDimensions(t_out)) {
        return;
    }
    textureStore(t_out, id.xy, resolve(texel(id)));
}
