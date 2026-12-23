// The glow of `deep_glow`: light is reduced level by level; each level's is
// blurred by a few of its texels, and from the coarsest level on they are laid
// over each other, enlarged for the next finer one.
//
// Rectangles are x0, y0, width, height in texels of their level; level 0 are the
// layer's pixels, and texel i of level n covers pixels i * 2^n .. (i + 1) * 2^n
// (fewer, the way a glow is narrow).

struct Glow {
    dst: vec4<i32>,
    a: vec4<i32>,
    b: vec4<i32>,
    c: vec4<i32>,
    // Where texel (0, 0) of texture A is in it (xy); its alpha: 0 premultiplied,
    // 1 straight, 2 opaque (z); flags (w).
    origin: vec4<u32>,
    weight: vec4<f32>,
    values: vec4<f32>,
    // Below x nothing glows, from y on everything; how much its saturation
    // counts (z), or that it does not have any (w).
    cut: vec4<f32>,
    // Which way a blur goes (xy); how far each channel's light is moved (xyz).
    along: vec4<f32>,
    // Colours of dim and bright light; how much of the first (w).
    tint: vec4<f32>,
    outer: vec4<f32>,
    // Tint's way (0: none) and tone curve (0: none), how much of the curve.
    tone: vec4<f32>,
    // Texels of the finer level in one of the coarser, each way (xy).
    ratio: vec4<f32>,
    // On each side: the weight of each channel, and how far.
    taps: array<vec4<f32>, 24>,
}

@group(0) @binding(0) var<uniform> u: Glow;
@group(0) @binding(1) var tex_a: texture_2d<f32>;
@group(0) @binding(2) var tex_b: texture_2d<f32>;
@group(0) @binding(3) var linear_clamp: sampler;
@group(0) @binding(4) var out: texture_storage_2d<WORKING_FORMAT, write>;
@group(0) @binding(5) var tex_c: texture_2d<f32>;

const SCREEN: u32 = 1u;
const UNMULT: u32 = 2u;
// Light is not the picture's numbers: the exponents in `values` apply.
const CURVED: u32 = 4u;
const CUT: u32 = 8u;
const LUMINANCE: u32 = 16u;
const MOVED: u32 = 32u;
const INPUT: u32 = 64u;

fn has(flag: u32) -> bool {
    return (u.origin.w & flag) != 0u;
}
const HUGE: f32 = 30000.0;

fn powers(x: vec3<f32>, e: f32) -> vec3<f32> {
    return select(vec3(0.0), exp2(e * log2(max(x, vec3(1e-30)))), x > vec3(1e-30));
}

// Texture A at `p` (its own texels), nothing around it.
fn picture(p: vec2<f32>) -> vec4<f32> {
    let size = vec2<f32>(u.a.zw);
    let at = clamp(p, vec2(0.5), size - 0.5);
    var c = textureSampleLevel(tex_a, linear_clamp, (at + vec2<f32>(u.origin.xy)) / vec2<f32>(textureDimensions(tex_a)), 0.0);
    if u.origin.z == 2u { c.a = 1.0; }
    if u.origin.z == 1u { c = vec4(c.rgb * c.a, c.a); }
    let inside = clamp(p + 0.5, vec2(0.0), vec2(1.0)) * clamp(size - p + 0.5, vec2(0.0), vec2(1.0));
    return c * (inside.x * inside.y);
}

// What of a colour (the 2.4th root of its numbers) glows.
fn passed(root: vec3<f32>) -> vec3<f32> {
    let low = u.cut.x;
    let high = max(u.cut.y, low + 1e-6);
    let most = max(root.r, max(root.g, root.b));
    let least = min(root.r, min(root.g, root.b));
    var x = vec4(root, (most - least) / max(most, 1e-6));
    if has(LUMINANCE) { x = vec4(vec3(dot(root, vec3(0.2126, 0.7152, 0.0722))), x.w); }
    let t = clamp((x - low) / (high - low), vec4(0.0), vec4(1.0));
    let on = t * t * (3.0 - 2.0 * t);
    if has(LUMINANCE) { return on.rgb; }
    return mix(mix(on.rgb, on.www, u.cut.z), vec3(1.0 - on.w), u.cut.w);
}

// The light a (premultiplied) pixel gives.
fn light(c: vec4<f32>) -> vec3<f32> {
    if c.a <= 0.0 { return vec3(0.0); }
    var rgb = max(c.rgb, vec3(0.0));
    if !has(CURVED | CUT) {
        if c.a < 1.0 { rgb *= pow(c.a, 1.4); }
    } else {
        var root = powers(rgb / c.a, 1.0 / 2.4) * min(c.a, 1.0);
        if has(CUT) { root *= passed(root); }
        rgb = powers(root, u.values.x);
    }
    return min(rgb, vec3(select(HUGE, 1.0, has(SCREEN))));
}

// Pixel `q` of texture A, nothing around it.
fn pixel(q: vec2<i32>) -> vec4<f32> {
    if any(q < vec2(0)) || any(q >= u.a.zw) { return vec4(0.0); }
    var c = textureLoad(tex_a, vec2<u32>(q) + u.origin.xy, 0);
    if u.origin.z == 2u { c.a = 1.0; }
    if u.origin.z == 1u { c = vec4(c.rgb * c.a, c.a); }
    return c;
}

// The share of a pixel at `d` from the middle.
fn share(d: vec2<f32>) -> vec2<f32> {
    return 0.5 * (max(vec2(0.0), 1.0 - abs(d - 0.75)) + max(vec2(0.0), 1.0 - abs(d + 0.75)));
}

// The light around `p`, over four pixels each way.
fn gathered(p: vec2<f32>) -> vec3<f32> {
    let a = picture(p + vec2(-0.75, -0.75));
    let b = picture(p + vec2(0.75, -0.75));
    let c = picture(p + vec2(-0.75, 0.75));
    let d = picture(p + vec2(0.75, 0.75));
    let least = min(min(a, b), min(c, d));
    let most = max(max(a, b), max(c, d));
    if most.a <= 0.0 { return vec3(0.0); }
    // The light of pixels that are part transparent, or cut off, is not the light of
    // their mean: a point would flicker as it moves.
    let bright = has(SCREEN) && max(most.r, max(most.g, most.b)) > 1.0;
    if !has(CURVED | CUT) && !bright && least.a > 0.999 {
        return light((a + b + c + d) * 0.25);
    }
    var sum = vec3(0.0);
    let first = vec2<i32>(floor(p - 1.25));
    for (var y = 0; y < 5; y++) {
        for (var x = 0; x < 5; x++) {
            let q = first + vec2(x, y);
            let w = share(vec2<f32>(q) + 0.5 - p);
            if w.x * w.y > 0.0 { sum += light(pixel(q)) * (w.x * w.y); }
        }
    }
    return sum;
}

// Level 1 from the picture.
@compute @workgroup_size(8, 8)
fn first(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(vec2<i32>(id.xy) >= u.dst.zw) { return; }
    let p = vec2<f32>(2 * (vec2<i32>(id.xy) + u.dst.xy) + 1 - u.a.xy);
    var sum: vec3<f32>;
    if has(MOVED) {
        sum = vec3(gathered(p - u.along.x).r, gathered(p - u.along.y).g, gathered(p - u.along.z).b);
    } else {
        sum = gathered(p);
    }
    textureStore(out, id.xy, vec4(sum, 1.0));
}

// The level above from this one. (Around the light of a level are two texels of
// nothing.)
@compute @workgroup_size(8, 8)
fn reduce(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(vec2<i32>(id.xy) >= u.dst.zw) { return; }
    let p = (vec2<f32>(vec2<i32>(id.xy) + u.dst.xy) + 0.5) * u.ratio.xy - vec2<f32>(u.a.xy);
    let d = 0.75 * (u.ratio.xy - 1.0);
    let s = 1.0 / vec2<f32>(textureDimensions(tex_a));
    var sum = textureSampleLevel(tex_a, linear_clamp, (p - d) * s, 0.0).rgb;
    sum += textureSampleLevel(tex_a, linear_clamp, (p + vec2(d.x, -d.y)) * s, 0.0).rgb;
    sum += textureSampleLevel(tex_a, linear_clamp, (p + vec2(-d.x, d.y)) * s, 0.0).rgb;
    sum += textureSampleLevel(tex_a, linear_clamp, (p + d) * s, 0.0).rgb;
    textureStore(out, id.xy, vec4(sum * 0.25, 1.0));
}

// A coarser level (texture B) at the centre of texel `t` of the next finer one,
// between its texels as a cubic b-spline (as it is, where both are as fine).
fn enlarged(t: vec2<i32>) -> vec3<f32> {
    let same = u.ratio.xy < vec2(1.5);
    let p = (vec2<f32>(t) + 0.5) / u.ratio.xy - vec2<f32>(u.b.xy) - select(vec2(0.5), vec2(0.25), same);
    let i = floor(p);
    let f = select(p - i, vec2(0.0), same);
    let g = 1.0 - f;
    let w0 = g * g * g / 6.0;
    let w1 = (4.0 - 6.0 * f * f + 3.0 * f * f * f) / 6.0;
    let w3 = f * f * f / 6.0;
    let w2 = 1.0 - w0 - w1 - w3;
    let low = w0 + w1;
    let high = w2 + w3;
    let s = 1.0 / vec2<f32>(textureDimensions(tex_b));
    let p0 = select(i - 0.5 + w1 / low, i + 0.5, same) * s;
    let p1 = select(i + 1.5 + w3 / high, i + 0.5, same) * s;
    return low.y * (low.x * textureSampleLevel(tex_b, linear_clamp, p0, 0.0).rgb
            + high.x * textureSampleLevel(tex_b, linear_clamp, vec2(p1.x, p0.y), 0.0).rgb)
        + high.y * (low.x * textureSampleLevel(tex_b, linear_clamp, vec2(p0.x, p1.y), 0.0).rgb
            + high.x * textureSampleLevel(tex_b, linear_clamp, p1, 0.0).rgb);
}

// `w` times the light `own` on what is there.
fn joined(own: vec3<f32>, w: vec3<f32>, there: vec3<f32>) -> vec3<f32> {
    if !has(SCREEN) { return min(own * w + there, vec3(HUGE)); }
    let rest = exp2(w * log2(max(1.0 - own, vec3(1e-7))));
    // (Small light in full: 1 - (1 - x) is not x in half the digits.)
    let part = select(1.0 - rest, own * w, own < vec3(1e-4));
    return part + there * (1.0 - part);
}

// Texture A under a Gaussian along `along` at texel `t` of its
// level.
fn blurred(t: vec2<i32>, along: vec2<f32>) -> vec3<f32> {
    let s = 1.0 / vec2<f32>(textureDimensions(tex_a));
    let p = (vec2<f32>(t - u.a.xy) + 0.5) * s;
    var sum = textureSampleLevel(tex_a, linear_clamp, p, 0.0).rgb * u.values.rgb;
    for (var i = 0u; i < u32(u.values.w); i++) {
        let tap = u.taps[i];
        let d = along * tap.w * s;
        sum += (textureSampleLevel(tex_a, linear_clamp, p + d, 0.0).rgb
            + textureSampleLevel(tex_a, linear_clamp, p - d, 0.0).rgb) * tap.rgb;
    }
    return sum;
}

// A level's light, blurred sideways.
@compute @workgroup_size(8, 8)
fn sideways(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(vec2<i32>(id.xy) >= u.dst.zw) { return; }
    textureStore(out, id.xy, vec4(blurred(vec2<i32>(id.xy) + u.dst.xy, u.along.xy), 1.0));
}

// And up and down, on the coarser levels (texture B).
@compute @workgroup_size(8, 8)
fn join(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(vec2<i32>(id.xy) >= u.dst.zw) { return; }
    let t = vec2<i32>(id.xy) + u.dst.xy;
    var there = vec3(0.0);
    if u.b.z > 0 { there = enlarged(t); }
    textureStore(out, id.xy, vec4(joined(blurred(t, u.along.xy), u.weight.xxx, there), 1.0));
}

// Level 1, which also gets its light as it is (texture C).
@compute @workgroup_size(8, 8)
fn finish(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(vec2<i32>(id.xy) >= u.dst.zw) { return; }
    let t = vec2<i32>(id.xy) + u.dst.xy;
    var there = vec3(0.0);
    if u.b.z > 0 { there = enlarged(t); }
    there = joined(blurred(t, u.along.xy), u.weight.xxx, there);
    let q = t - u.c.xy;
    var own = vec3(0.0);
    if all(q >= vec2(0)) && all(q < u.c.zw) { own = textureLoad(tex_c, q, 0).rgb; }
    textureStore(out, id.xy, vec4(joined(own, u.weight.yyy, there), 1.0));
}

// Light `g` under the tint `c`.
fn under_tint(g: vec3<f32>, c: vec3<f32>) -> vec3<f32> {
    if u.tone.x == 2.0 {
        let x = powers(g, 0.45);
        let y = powers(c, 0.45);
        return powers(select(1.0 - 2.0 * (1.0 - x) * (1.0 - y), 2.0 * x * y, x < vec3(0.5)), 1.0 / 0.45);
    }
    let h = min(g, vec3(1.0));
    return (1.0 - 2.0 * c) * h * h + 2.0 * h * c;
}

fn tinted(g: vec3<f32>) -> vec3<f32> {
    let bright = min(g, vec3(1.0));
    if u.tone.x == 1.0 {
        let c = mix(u.tint.rgb, u.outer.rgb, bright);
        return g * max(1.0 + (c - 1.0) * u.tint.w, vec3(0.0));
    }
    let r = mix(under_tint(g, u.tint.rgb), under_tint(g, u.outer.rgb), bright);
    return max(g + (r - g) * u.tint.w, vec3(0.0));
}

fn hable(x: vec3<f32>) -> vec3<f32> {
    return (x * (0.15 * x + 0.05) + 0.004) / (x * (0.15 * x + 0.5) + 0.06) - 0.02 / 0.3;
}

// The published tone curves, in the order of the menu.
fn toned(g: vec3<f32>) -> vec3<f32> {
    switch u32(u.tone.y) {
        case 3u: { return clamp(g * (2.51 * g + 0.03) / (g * (2.43 * g + 0.59) + 0.14), vec3(0.0), vec3(1.0)); }
        case 4u: {
            let x = max(g - 0.004, vec3(0.0));
            return powers(x * (6.2 * x + 0.5) / (x * (6.2 * x + 1.7) + 0.06), 2.2);
        }
        case 5u: { return hable(2.0 * g) / hable(vec3(11.2)); }
        case 6u: { return g / (1.0 + g); }
        default: { return g * (1.0 + g / 16.0) / (1.0 + g); }
    }
}

// The picture (texture A) and the glow (level 1, texture B). Both are laid over
// each other in the 2.4th root of their numbers.
@compute @workgroup_size(8, 8)
fn compose(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(vec2<i32>(id.xy) >= u.dst.zw) { return; }
    let t = vec2<i32>(id.xy) + u.dst.xy;
    let q = t - u.a.xy;
    var c = vec4(0.0);
    if all(q >= vec2(0)) && all(q < u.a.zw) {
        c = textureLoad(tex_a, vec2<u32>(q) + u.origin.xy, 0);
        if u.origin.z == 2u { c.a = 1.0; }
        if u.origin.z == 0u && c.a > 0.0 { c = vec4(max(c.rgb, vec3(0.0)) / c.a, c.a); }
    }
    let root = powers(c.rgb, 1.0 / 2.4) * c.a;
    if has(INPUT) {
        var on = vec3(1.0);
        if has(CUT) { on = passed(root); }
        textureStore(out, id.xy, vec4(powers(root * on, 2.4), 1.0));
        return;
    }
    let opacity = u.values.w;
    let under = root * opacity;
    var over = max(enlarged(t), vec3(0.0)) * u.values.y;
    if u.tone.x > 0.0 { over = tinted(over); }
    if u.tone.y > 0.0 { over = mix(over, toned(over), u.tone.z); }
    if has(SCREEN) { over = min(over, vec3(1.0)); }
    over = powers(over, u.values.z);
    var sum = under + over;
    if has(SCREEN) { sum -= under * over; }
    var alpha = 1.0;
    if has(UNMULT) {
        let glow = min(max(over.r, max(over.g, over.b)), 1.0);
        alpha = glow + c.a * opacity * (1.0 - glow);
    }
    textureStore(out, id.xy, vec4(powers(sum / max(alpha, 1e-6), 2.4) * alpha, alpha));
}
