// CC Vector Blur (AE 26.2.1): the mean of a pixel and of those before it on a straight
// line, its own way, one pixel apart. Long lines go in two passes: the mean of `stride`
// pixels around each (`short`), then of those as far apart.
struct Line {
    image: FxImage,
    way: FxImage,
    roi: vec4i,
    kind: u32,
    stride: u32,
    short: u32,
    store: u32,
}
@group(0) @binding(0) var<uniform> u: Line;
@group(0) @binding(1) var src: texture_2d<f32>;
@group(0) @binding(2) var ways: texture_2d<f32>;
@group(0) @binding(3) var out: texture_storage_2d<WORKING_FORMAT, write>;
@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    let xy = u.roi.xy + vec2i(id.xy);
    if any(xy >= u.roi.zw) { return; }
    let start = vec2f(xy) + 0.5;
    let mine = textureLoad(ways, clamp(xy - vec2i(u.way.origin * u.way.scale), vec2i(0), vec2i(u.way.size) - 1), 0).xyz;
    let brief = u.short != 0u;
    let apart = select(f32(u.stride), 1.0, brief);
    let long = select(max(1.0, mine.z), f32(u.stride), brief);
    // Natural and Direction Fading end at the pixel, the others go on as far.
    var ahead = select(0.0, 0.5 * mine.z, u.kind >= 2u && u.kind <= 4u);
    if brief { ahead = 0.5 * (long - 1.0); }
    var sum = vec4f(0.0);
    var all = 0.0;
    for (var t = 0.0; t < long; t += apart) {
        var w = min(apart, long - t);
        let middle = t + 0.5 * (apart - 1.0);
        if u.kind == 5u && !brief { w *= max(0.0, 1.0 - middle / long); }
        sum += w * fx_filtered(src, u.image, start + (ahead - middle) * mine.xy);
        all += w;
    }
    textureStore(out, id.xy, fx_stored(sum / max(all, 1e-6), u.store));
}
