struct Scatter {
    input: FxImage, roi: vec4i, layer: vec4i,
    amount: f32, right: f32, left: f32, mode: u32,
    store: u32,
}
@group(0) @binding(0) var<uniform> u: Scatter;
@group(0) @binding(1) var source: texture_2d<f32>;
@group(0) @binding(2) var output_tex: texture_storage_2d<WORKING_FORMAT, write>;

fn hash32(x: u32) -> u32 {
    var h = x ^ (x >> 16u);
    h *= 0x7feb352du;
    h ^= h >> 15u;
    h *= 0x846ca68bu;
    return h ^ (h >> 16u);
}
fn random(x: u32) -> f32 { return f32(hash32(x) >> 8u) / 16777216.; }

fn blend(a: vec4f, b: vec4f) -> vec4f {
    let alpha = a.a + (1. - a.a) * b.a;
    switch u.mode {
        case 2u: { return vec4f(a.rgb + b.rgb - a.rgb * b.rgb, alpha); }
        case 3u: { return vec4f(a.rgb + b.rgb, alpha); }
        case 4u: { return a + b; }
        default: { return a + (1. - a.a) * b; }
    }
}

// CC Scatterize (AE 26.2.1): each pixel of the layer is a point in space. The layer is turned
// about its level middle line, by Left Twist at its left edge and Right Twist at its right, and
// seen from as far as it is wide; and Scatter throws each point up to twice as many pixels any
// way. A point covers the pixels it lies between, each by its share.
// (Of a pixel nearly by itself it covers less.)
fn layer_at(at: vec2f, share: f32) -> vec4f {
    let q = floor(at);
    if any(q < vec2f(0.)) || any(q >= vec2f(u.layer.zw - u.layer.xy)) { return vec4f(0.); }
    return share * (1. - .25 * share) * fx_sample(source, u.input, q + vec2f(u.layer.xy) + .5, false);
}
// Points lying closer hide more.
fn denser(c: vec4f, many: f32) -> vec4f {
    if u.mode == 4u { return c * many; }
    if c.a <= 0. || abs(many - 1.) < .0001 || c.a >= 1. { return c; }
    let alpha = 1. - pow(1. - c.a, many);
    return c * alpha / c.a;
}
// What is seen at `seen`, from the middle of the layer, before anything is thrown about: of one
// point there, or of the four about it, each by its share.
fn before(seen: vec2f, one: bool) -> vec4f {
    let size = max(vec2f(1.), vec2f(u.layer.zw - u.layer.xy));
    let turned = u.right != 0. || u.left != 0.;
    // How far it is turned hangs on where it was: as it is no farther off, nor nearer, than
    // half the layer is high, that is not far. There it is looked for piece by piece.
    let reach = abs(seen.x) * (.5 * size.y + 1.) / size.x + .5;
    var pieces = 1u;
    if turned { pieces = u32(clamp(32. * abs((u.right - u.left) * reach) / size.x + 3., 3., 64.)); }
    var found = vec4f(0.);
    var from_ = vec2f(0.);
    for (var i = 0u; i <= pieces; i++) {
        var at = seen;
        var many = 1.;
        if turned {
            var x = seen.x + reach * (2. * f32(i) / f32(pieces) - 1.);
            let to = vec2f(x, missed(x, seen, size));
            if i == 0u || (from_.y < 0.) == (to.y < 0.) { from_ = to; continue; }
            var a = from_;
            var b = to;
            from_ = to;
            // Where the line between the two ends is nothing, again and again; an end that stays
            // counts for half.
            for (var k = 0; k < 6; k++) {
                x = clamp((a.x * b.y - b.x * a.y) / (b.y - a.y), min(a.x, b.x), max(a.x, b.x));
                let c = vec2f(x, missed(x, seen, size));
                if abs(c.y) < .01 { break; }
                if (c.y < 0.) == (a.y < 0.) { a = c; b.y *= .5; } else { b = c; a.y *= .5; }
            }
            let angle = mix(u.left, u.right, x / size.x + .5);
            let flat_ = cos(angle) - seen.y * sin(angle) / size.x;
            at = vec2f(x, seen.y / select(flat_, .000001, abs(flat_) < .000001));
            if abs(at.y) > .5 * size.y + .5 { continue; }
            let near = 1. / (1. + at.y * sin(angle) / size.x);
            many = min(1. / max(.001, abs(cos(angle)) * near * near * near), 64.);
        } else if i > 0u {
            break;
        }
        // (The middle is that of a pixel.)
        at += .5 * size + .5;
        var here = vec4f(0.);
        if one {
            here = layer_at(at, 1.);
        } else {
            let low = floor(at - .5);
            let part = at - .5 - low;
            for (var k = 0u; k < 4u; k++) {
                let next = vec2f(vec2u(k & 1u, k >> 1u));
                let share = mix(1. - part, part, next);
                here = blend(layer_at(low + next + .5, share.x * share.y), here);
            }
        }
        found = blend(denser(here, many), found);
    }
    return found;
}
// Nothing where a point that was at `x` is seen at `seen`.
fn missed(x: f32, seen: vec2f, size: vec2f) -> f32 {
    let angle = mix(u.left, u.right, x / size.x + .5);
    let flat_ = cos(angle) - seen.y * sin(angle) / size.x;
    let high = .5 * size.y + 1.;
    let y = clamp(seen.y / select(flat_, .000001, abs(flat_) < .000001), -high, high);
    return x - seen.x * (1. + y * sin(angle) / size.x);
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) gid: vec3u) {
    let xy = vec2i(gid.xy);
    if any(xy >= u.roi.zw - u.roi.xy) { return; }
    let pos = u.roi.xy + xy;
    let seen = vec2f(pos) - .5 * vec2f(u.layer.xy + u.layer.zw);
    let thrown = min(2. * abs(u.amount), 1.);
    var result = vec4f(0.);
    if thrown > 0. {
        // The points of the pixels round about, one to each on the average.
        for (var i = 0; i < 9; i++) {
            let cell = pos + vec2i(i % 3, i / 3) - 1;
            let key = hash32(hash32(bitcast<u32>(cell.x)) + bitcast<u32>(cell.y) * 0x9e3779b9u);
            let v = random(key);
            let points = u32(v > .367879) + u32(v > .735759) + u32(v > .919699) + u32(v > .981012);
            for (var k = 0u; k < points; k++) {
                let seed = key + 5u * k;
                let off = vec2f(cell - pos) + vec2f(random(seed + 1u), random(seed + 2u)) - .5;
                let near = 1. - abs(off);
                if any(near <= vec2f(0.)) { continue; }
                let way = (2. * vec2f(random(seed + 3u), random(seed + 4u)) - 1.) * 2. * u.amount;
                let was = seen + off - way;
                let share = near.x * near.y;
                var point = vec4f(0.);
                if u.right == 0. && u.left == 0. {
                    point = layer_at(was + .5 * vec2f(u.layer.zw - u.layer.xy) + .5, share);
                } else {
                    point = share * (1. - .25 * share) / .75 * before(was, true);
                }
                result = blend(point, result);
            }
        }
    }
    if thrown < 1. { result = mix(before(seen, false), result, thrown); }
    // (Alpha Add: no more than there can be.)
    if u.mode == 4u { result /= max(1., result.a); }
    textureStore(output_tex, xy, fx_stored(result, u.store));
}
