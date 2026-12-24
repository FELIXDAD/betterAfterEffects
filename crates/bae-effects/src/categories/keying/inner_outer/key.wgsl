struct Key {
    image: FxImage,
    // The pixels this pass writes, all of the layer's, and what of them `places` and
    // `strokes` have.
    roi: vec4i,
    layer: vec4i,
    field: vec4i,
    strokes: vec4i,
    // The first pixels of the pictures before.
    a_at: vec2i,
    b_at: vec2i,
    c_at: vec2i,
    step: vec2i,
    // Of the least or most with a step more; the feather.
    share: f32,
    threshold: f32,
    blend: f32,
    how: u32,
    store: u32,
    pad_a: u32,
    pad_b: vec2u,
}
@group(0) @binding(0) var<uniform> u: Key;
@group(0) @binding(1) var input_tex: texture_2d<f32>;
@group(0) @binding(2) var a_tex: texture_2d<f32>;
@group(0) @binding(3) var b_tex: texture_2d<f32>;
@group(0) @binding(4) var c_tex: texture_2d<f32>;
@group(0) @binding(5) var places_tex: texture_2d_array<u32>;
@group(0) @binding(6) var strokes_tex: texture_2d<f32>;
@group(0) @binding(7) var out_tex: texture_storage_2d<WORKING_FORMAT, write>;

const BACKGROUND: u32 = 1u;
const INVERTED: u32 = 2u;
const LEAST: u32 = 4u;
const HAS_ALPHA: u32 = 8u;
const HAS_STROKES: u32 = 16u;
// (`MARK` in field.rs.)
const MARK: u32 = 0x8000u;

fn is(flag: u32) -> bool { return (u.how & flag) != 0u; }
fn colour(p: vec2i) -> vec4f { return fx_bilinear(input_tex, u.image, vec2f(p) + 0.5, true); }
fn place(p: vec2i) -> vec4u {
    let at = clamp(p, u.field.xy, u.field.zw - 1) - u.field.xy;
    return textureLoad(places_tex, at, 0, 0);
}
// 11 to the (1 - v v), less one: 0 at 1. (What is left undivided falls out.)
fn bell(v: f32) -> f32 { return exp2(3.4594316 * (1.0 - v * v)) - 1.0; }

// The nearest certain colours, blurred across. (No loop: a compiler may unroll it.)
fn from_place(p: vec2i, d: i32) -> vec4f {
    let x = p.x + d;
    if x < u.layer.x || x >= u.layer.z { return vec4f(0.0); }
    let s = place(vec2i(x, p.y));
    let at = select(s.xy, s.zw, is(BACKGROUND)) & vec2u(MARK - 1u);
    return vec4f(colour(u.layer.xy + vec2i(at)).rgb, 1.0) * bell(f32(d) * 0.25);
}
fn uncertain(x: i32, y: i32) -> bool {
    let s = place(vec2i(x, y));
    return ((s.x | s.z) & MARK) == 0u;
}
// (Only for the rows that `settle` reads.)
fn gathered(p: vec2i) -> vec4f {
    if !(uncertain(p.x, p.y) || uncertain(p.x, p.y - 1) || uncertain(p.x, p.y + 1)
        || uncertain(p.x, p.y - 2) || uncertain(p.x, p.y + 2)
        || uncertain(p.x, p.y - 3) || uncertain(p.x, p.y + 3)) { return vec4f(0.0); }
    let s = from_place(p, 0) + from_place(p, -1) + from_place(p, 1) + from_place(p, -2)
        + from_place(p, 2) + from_place(p, -3) + from_place(p, 3);
    return vec4f(s.rgb / s.a, 1.0);
}
@compute @workgroup_size(8, 8)
fn gather(@builtin(global_invocation_id) id: vec3u) {
    let p = u.roi.xy + vec2i(id.xy);
    if any(p >= u.roi.zw) { return; }
    textureStore(out_tex, vec2i(id.xy), gathered(p));
}

// And down.
fn from_row(p: vec2i, d: i32) -> vec4f {
    let y = p.y + d;
    if y < u.layer.y || y >= u.layer.w { return vec4f(0.0); }
    return vec4f(textureLoad(a_tex, vec2i(p.x, y) - u.a_at, 0).rgb, 1.0) * bell(f32(d) * 0.25);
}
fn settled(p: vec2i) -> vec4f {
    let s = place(p);
    if ((s.x | s.z) & MARK) != 0u { return vec4f(0.0); }
    let c = from_row(p, 0) + from_row(p, -1) + from_row(p, 1) + from_row(p, -2)
        + from_row(p, 2) + from_row(p, -3) + from_row(p, 3);
    return vec4f(c.rgb / c.a, 1.0);
}
@compute @workgroup_size(8, 8)
fn settle(@builtin(global_invocation_id) id: vec3u) {
    let p = u.roi.xy + vec2i(id.xy);
    if any(p >= u.roi.zw) { return; }
    textureStore(out_tex, vec2i(id.xy), settled(p));
}

// How far `c` is from the background's colour to the foreground's.
fn keyed(p: vec2i, s: vec4u, c: vec3f) -> f32 {
    if (s.x & MARK) != 0u { return 1.0; }
    if (s.z & MARK) != 0u { return 0.0; }
    let back = textureLoad(b_tex, p - u.b_at, 0).rgb;
    let way = textureLoad(a_tex, p - u.a_at, 0).rgb - back;
    let long = dot(way, way);
    if long <= 1e-9 { return 0.0; }
    return round(saturate(dot(c - back, way) / long) * 32768.0) / 32768.0;
}
// Edge Threshold.
fn limited(a: f32) -> f32 {
    if u.threshold <= 0.0 || a <= 0.0 || a >= 1.0 { return a; }
    return a / (1.0 + exp(25.5 * (u.threshold - a)));
}
fn alpha_of(key: f32, own: f32) -> f32 {
    return select(key * own, own - key * own, is(INVERTED));
}
@compute @workgroup_size(8, 8)
fn matte(@builtin(global_invocation_id) id: vec3u) {
    let p = u.roi.xy + vec2i(id.xy);
    if any(p >= u.roi.zw) { return; }
    let c = colour(p);
    let a = limited(alpha_of(keyed(p, place(p), c.rgb), c.a));
    textureStore(out_tex, vec2i(id.xy), vec4f(a, 0.0, 0.0, 0.0));
}

fn matte_at(p: vec2i) -> f32 { return textureLoad(a_tex, p - u.a_at, 0).r; }
// Edge Thin: the least or the most of three, which with the passes before are more.
@compute @workgroup_size(8, 8)
fn thin(@builtin(global_invocation_id) id: vec3u) {
    let p = u.roi.xy + vec2i(id.xy);
    if any(p >= u.roi.zw) { return; }
    let own = matte_at(p);
    let before = matte_at(max(p - u.step, u.roi.xy));
    let after = matte_at(min(p + u.step, u.roi.zw - 1));
    var a = own;
    if is(LEAST) {
        a = min(own, min(before, after));
    } else {
        a = max(own, max(before, after));
    }
    textureStore(out_tex, vec2i(id.xy), vec4f(limited(mix(own, a, u.share)), 0.0, 0.0, 0.0));
}

// Edge Feather.
@compute @workgroup_size(8, 8)
fn feather(@builtin(global_invocation_id) id: vec3u) {
    let p = u.roi.xy + vec2i(id.xy);
    if any(p >= u.roi.zw) { return; }
    let reach = min(i32(ceil(u.share)), 256);
    var sum = matte_at(p) * bell(0.0);
    var whole = bell(0.0);
    for (var d = 1; d <= reach; d += 1) {
        let weight = max(bell(f32(d) / (u.share + 1.0)), 0.0);
        let before = p - u.step * d;
        let after = p + u.step * d;
        if all(before >= u.roi.xy) { sum += matte_at(before) * weight; whole += weight; }
        if all(after < u.roi.zw) { sum += matte_at(after) * weight; whole += weight; }
    }
    textureStore(out_tex, vec2i(id.xy), vec4f(sum / whole, 0.0, 0.0, 0.0));
}

fn stroke(p: vec2i) -> vec2f {
    if !is(HAS_STROKES) || any(p < u.strokes.xy) || any(p >= u.strokes.zw) { return vec2f(0.0); }
    let s = textureLoad(strokes_tex, p - u.strokes.xy, 0).xy;
    return select(s, s.yx, is(INVERTED));
}
fn finished(p: vec2i) -> vec4f {
    let c = colour(p);
    // (Beyond the layer there is only background.)
    if any(p < u.layer.xy) || any(p >= u.layer.zw) {
        return fx_output(c.rgb, c.a * select(u.blend, 1.0, is(INVERTED)), u32(u.store == 1u));
    }
    let s = place(p);
    let key = keyed(p, s, c.rgb);
    var a = 0.0;
    if is(HAS_ALPHA) {
        a = textureLoad(c_tex, p - u.c_at, 0).r;
    } else {
        a = limited(alpha_of(key, c.a));
    }
    // The clean-up: After Effects adds a fiftieth more than it takes away.
    let brush = stroke(p);
    a = saturate(min(a + brush.x * 1.02, 1.0) - brush.y);
    // The colour is the certain one's, the more so the less there is of it. (The brush
    // brings the picture's own back.)
    var rgb = c.rgb;
    if ((s.x | s.z) & MARK) == 0u && brush.x <= 0.0 {
        var certain = vec3f(0.0);
        if is(INVERTED) {
            certain = textureLoad(b_tex, p - u.b_at, 0).rgb;
        } else {
            certain = textureLoad(a_tex, p - u.a_at, 0).rgb;
        }
        let own = 2.0 * select(key, 1.0 - key, is(INVERTED)) - 1.0;
        rgb = mix(certain, c.rgb, max(own, 0.0));
    }
    if u.blend > 0.0 {
        let both = a * (1.0 - u.blend) + c.a * u.blend;
        rgb = (rgb * a * (1.0 - u.blend) + c.rgb * c.a * u.blend) / max(both, 1e-6);
        a = both;
    }
    return fx_output(rgb, a, u32(u.store == 1u));
}
@compute @workgroup_size(8, 8)
fn finish(@builtin(global_invocation_id) id: vec3u) {
    let p = u.roi.xy + vec2i(id.xy);
    if any(p >= u.roi.zw) { return; }
    textureStore(out_tex, vec2i(id.xy), fx_stored(finished(p), max(u.store, 1u)));
}
