// CC Mr. Smoothie as AE 26.2.1: a table of the colors on the way from Sample A to
// Sample B, and what the flow makes of it. Everything premultiplied, the alpha too.
struct Smoothie {
    image: FxImage,
    flow: FxImage,
    roi: vec4i,
    // Points in texels of `image`.
    a: vec2f,
    b: vec2f,
    // In steps of the table.
    phase: f32,
    color_loop: u32,
    float_depth: u32,
}
@group(0) @binding(0) var<uniform> u: Smoothie;
@group(0) @binding(1) var image: texture_2d<f32>;
@group(0) @binding(2) var flow: texture_2d<f32>;
@group(0) @binding(3) var colors: texture_2d<f32>;
@group(0) @binding(4) var dst: texture_storage_2d<WORKING_FORMAT, write>;

const ENTRIES: u32 = 257u;

// Each entry: the mean of a square four steps wide, at least a pixel, to the fraction
// of a pixel. Nothing is beside the layer.
@compute @workgroup_size(8, 8)
fn table(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= ENTRIES || id.y > 0u { return; }
    var t = fract((f32(id.x) + u.phase) / f32(ENTRIES));
    if u.color_loop >= 3u { t = 1.0 - abs(2.0 * t - 1.0); }
    if u.color_loop == 2u || u.color_loop == 4u { t = 1.0 - t; }
    let side = max(4.0 * length(u.b - u.a) / f32(ENTRIES), 1.0);
    let lo = mix(u.a, u.b, t) + 0.5 - 0.5 * side;
    let hi = lo + side;
    let start = max(vec2i(floor(lo)), vec2i(0));
    let end = min(vec2i(ceil(hi)), vec2i(u.image.size));
    var sum = vec4f(0.0);
    for (var y = start.y; y < end.y; y++) {
        let down = min(hi.y, f32(y + 1)) - max(lo.y, f32(y));
        for (var x = start.x; x < end.x; x++) {
            let across = min(hi.x, f32(x + 1)) - max(lo.x, f32(x));
            sum += down * across * fx_load(image, u.image, vec2i(x, y), false);
        }
    }
    textureStore(dst, id.xy, sum / (side * side));
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    let xy = u.roi.xy + vec2i(id.xy);
    if any(xy >= u.roi.zw) { return; }
    let at = 256.0 * fx_sample(flow, u.flow, vec2f(xy) + 0.5, false).r;
    let i = min(i32(at), 255);
    let c = mix(textureLoad(colors, vec2i(i, 0), 0), textureLoad(colors, vec2i(i + 1, 0), 0),
        at - f32(i));
    if u.float_depth != 0u { textureStore(dst, id.xy, c); return; }
    let alpha = saturate(c.a);
    textureStore(dst, id.xy, vec4f(clamp(c.rgb, vec3f(0.0), vec3f(alpha)), alpha));
}
