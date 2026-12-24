// How high Caustics' water is: how light a layer is that is stretched over the picture,
// smoothed along the rows, then down the columns. (Nothing beyond its edges counts.)
struct Water {
    image: FxImage,
    layer: vec4i,
    // What the source and what is written covers.
    source: vec4i,
    zone: vec4i,
    // How high white is; how far the smoothing goes, and what is left of a neighbour.
    high: f32,
    reach: i32,
    falls: f32,
    pad: f32,
}
@group(0) @binding(0) var<uniform> u: Water;
@group(0) @binding(1) var source: texture_2d<f32>;
@group(0) @binding(2) var heights: texture_storage_2d<r32float, write>;

fn light(q: vec2i) -> f32 {
    let size = vec2f(u.layer.zw - u.layer.xy);
    let uv = (vec2f(q - u.layer.xy) + 0.5) / size;
    let own = vec2f(u.image.size) / u.image.scale;
    let edge = 0.5 / u.image.scale;
    let c = fx_bilinear(source, u.image, u.image.origin + clamp(uv * own, vec2f(edge), own - edge), false);
    return dot(c.rgb, vec3f(1.0 / 3.0)) * u.high;
}
fn part(k: i32) -> f32 { return exp(-f32(k * k) * u.falls); }

@compute @workgroup_size(8, 8)
fn across(@builtin(global_invocation_id) id: vec3u) {
    let q = u.zone.xy + vec2i(id.xy);
    if any(q >= u.zone.zw) { return; }
    var sum = vec2f(0.0);
    for (var k = -u.reach; k <= u.reach; k++) {
        let at = q.x + k;
        if at < u.layer.x || at >= u.layer.z { continue; }
        sum += vec2f(light(vec2i(at, q.y)), 1.0) * part(k);
    }
    textureStore(heights, vec2i(id.xy), vec4f(sum.x / sum.y));
}
@compute @workgroup_size(8, 8)
fn down(@builtin(global_invocation_id) id: vec3u) {
    let q = u.zone.xy + vec2i(id.xy);
    if any(q >= u.zone.zw) { return; }
    var sum = vec2f(0.0);
    for (var k = -u.reach; k <= u.reach; k++) {
        let at = q.y + k;
        if at < u.layer.y || at >= u.layer.w { continue; }
        sum += vec2f(textureLoad(source, vec2i(q.x, at) - u.source.xy, 0).r, 1.0) * part(k);
    }
    textureStore(heights, vec2i(id.xy), vec4f(sum.x / sum.y));
}
