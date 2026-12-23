// FUNCTION over the picture, with its uniform `u` (`PixelFunction`).
@group(0) @binding(0) var<uniform> u: UNIFORM;
@group(0) @binding(1) var dst: texture_storage_2d<WORKING_FORMAT,write>;
@group(0) @binding(2) var src: texture_2d<f32>;

@compute @workgroup_size(8,8)
fn pixels(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= textureDimensions(dst)) { return; }
    let c = textureLoad(src, vec2<i32>(id.xy) + u.origin, 0);
    textureStore(dst, vec2<i32>(id.xy), FUNCTION(c));
}
