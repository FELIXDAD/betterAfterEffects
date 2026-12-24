// CC Vector Blur (AE 26.2.1), the first of its passes: which way each pixel is blurred
// (xy, a pixel long) and over how many pixels (z).
struct Way {
    map: FxImage,
    unused: FxImage,
    roi: vec4i,
    // Amount and Ridge Smoothness, Angle Offset in radians, pixels of this image to
    // one of the layer.
    amount: f32,
    ridge: f32,
    turn: f32,
    scale: f32,
    kind: u32,
}
@group(0) @binding(0) var<uniform> u: Way;
@group(0) @binding(1) var map: texture_2d<f32>;
@group(0) @binding(2) var other: texture_2d<f32>;
@group(0) @binding(3) var out: texture_storage_2d<WORKING_FORMAT, write>;
fn height(p: vec2i) -> f32 {
    let q = clamp(p - vec2i(u.map.origin * u.map.scale), vec2i(0), vec2i(u.map.size) - 1);
    return textureLoad(map, q, 0).r;
}
@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    let p = u.roi.xy + vec2i(id.xy);
    if any(p >= u.roi.zw) { return; }
    var way = vec2f(0.0);
    var long = abs(u.amount);
    if u.kind >= 4u {
        // The Property is the direction: a full turn from down.
        let a = 6.28318531 * (height(p) + 0.25);
        way = vec2f(cos(a), sin(a));
    } else {
        // Towards what is bright, the further the steeper, up to Amount.
        // From the pixel before; the first ones have that of the next.
        let q = max(p, vec2i(u.map.origin * u.map.scale) + 1);
        let slope = u.scale * (height(q) - vec2f(height(q - vec2i(1, 0)), height(q - vec2i(0, 1))));
        let steep = length(slope);
        if steep > 0.0 { way = slope / steep; }
        long *= steep / max(length(vec2f(steep, 0.002 * u.ridge)), 1e-9);
        if u.kind == 3u { way = vec2f(way.y, -way.x); }
    }
    let c = cos(u.turn);
    let s = sin(u.turn);
    way = sign(u.amount) * vec2f(c * way.x - s * way.y, s * way.x + c * way.y);
    textureStore(out, id.xy, vec4f(way, long * u.scale, 1.0));
}
