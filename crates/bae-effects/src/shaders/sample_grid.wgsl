struct Params {
    input: FxImage,
    rect: vec4i,
}
@group(0) @binding(0) var<uniform> u: Params;
@group(0) @binding(1) var src: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<WORKING_FORMAT, write>;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    let t = vec2i(id.xy);
    if any(t >= u.rect.zw - u.rect.xy) { return; }
    let p = vec2f(t + u.rect.xy) + 0.5;
    if u.input.scale <= 1.0 {
        textureStore(dst, t, fx_bilinear(src, u.input, p, false));
        return;
    }
    // Integrate the source footprint so a thin opaque stroke on transparency
    // contributes even when it falls between two reduced-grid centres.
    let lo = (p - 0.5 - u.input.origin) * u.input.scale;
    let hi = lo + u.input.scale;
    let start = max(vec2i(floor(lo)), vec2i(0));
    let end = min(vec2i(ceil(hi)), vec2i(u.input.size));
    var sum = vec4f(0.0);
    for (var y = start.y; y < end.y; y++) {
        let wy = min(hi.y, f32(y + 1)) - max(lo.y, f32(y));
        for (var x = start.x; x < end.x; x++) {
            let wx = min(hi.x, f32(x + 1)) - max(lo.x, f32(x));
            sum += wx * wy * fx_load(src, u.input, vec2i(x, y), false);
        }
    }
    textureStore(dst, t, sum / (u.input.scale * u.input.scale));
}
