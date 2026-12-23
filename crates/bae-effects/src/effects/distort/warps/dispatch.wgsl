@compute @workgroup_size(8,8,1)
fn main(@builtin(global_invocation_id) gid:vec3u) {
    let q=vec2i(gid.xy);
    if any(q>=u.rect.zw-u.rect.xy) {return;}
    let p=vec2f(q+u.rect.xy)+0.5;
    textureStore(dst,q,fx_stored(warp(p),u.store));
}
