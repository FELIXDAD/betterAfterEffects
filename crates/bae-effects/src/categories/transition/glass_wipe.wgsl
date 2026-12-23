// As CC Glass Wipe of AE 26.2.1. What is bright in the Gradient Layer goes first. The
// border, two boxes of Softness and three quarters of it wide to each side, is a
// slope of glass: both layers are seen displaced along it and blurred, and it shines
// in a light from the upper left, lower the less soft the border is. All layers are
// stretched to this one's size.
fn stretched(p: vec2f, img: FxImage) -> vec2f {
    let share = (p - vec2f(u.layer.xy)) / max(vec2f(u.layer.zw - u.layer.xy), vec2f(1.0));
    return img.origin + share * vec2f(img.size) / img.scale;
}
fn within(p: vec2f) -> vec2f {
    return clamp(p, vec2f(u.layer.xy) + 0.5, vec2f(u.layer.zw) - 0.5);
}
// The mean of `t`, which lies in `place`, around `p`, `side` to each side, both in this
// layer's pixels: of its straight colours, as the plug-in mixes them.
const TAPS = 16.0;
fn mean(t: texture_2d<f32>, img: FxImage, place: vec4f, p: vec2f, side: vec2f) -> vec4f {
    let size = place.zw - place.xy;
    let ratio = size / max(vec2f(u.layer.zw - u.layer.xy), vec2f(1.0));
    let reach = max(side * ratio, vec2f(0.5));
    var lo = (p - vec2f(u.layer.xy)) * ratio - reach;
    // As the plug-in does past the edges: the end that is over is turned back, and
    // the rest lies before it.
    lo = select(lo, 2.0 * size - lo - 4.0 * reach, lo + 2.0 * reach > size);
    lo = select(lo, -lo, lo < vec2f(0.0));
    let hi = lo + 2.0 * reach;
    // Where there are too many pixels it takes some of them, evenly spread.
    let first = floor(lo);
    let count = ceil(hi) - first;
    let stride = max(vec2f(1.0), count / TAPS);
    var sum = vec4f(0.0);
    var all = 0.0;
    for (var y = 0.0; y < min(count.y, TAPS); y += 1.0) {
        let top = first.y + y * stride.y;
        let high = min(hi.y, top + stride.y) - max(lo.y, top);
        for (var x = 0.0; x < min(count.x, TAPS); x += 1.0) {
            let left = first.x + x * stride.x;
            let w = high * (min(hi.x, left + stride.x) - max(lo.x, left));
            let twice = 2.0 * size;
            var q = floor(vec2f(left, top) + 0.5 * stride);
            q -= twice * floor(q / twice);
            q = select(q, twice - 1.0 - q, q >= size);
            sum += w * fx_sample(t, img, place.xy + q + 0.5, true);
            all += w;
        }
    }
    return sum / all;
}

// First pass: what is not gone yet.
fn edge(p: vec2f) -> vec4f {
    var bright = 0.0;
    if has(0u) { bright = dot(aux_a(stretched(within(p), u.images[1])).rgb, vec3f(1.0 / 3.0)); }
    return vec4f(vec3f(select(0.0, 1.0, bright <= 1.0 - value(1u) * 0.01)), 1.0);
}

fn second(p: vec2f) -> vec4f {
    if !has(0u) { return vec4f(0.0); }
    return fx_bilinear(map_a, u.images[1], stretched(within(p), u.images[1]), false);
}
fn stays(p: vec2f) -> f32 {
    return aux_b(within(p)).r;
}
fn evaluate(p: vec2f) -> vec4f {
    if u.index == 1u { return edge(p); }
    if value(1u) <= 0.0 { return original(p); }
    if value(1u) >= 100.0 { return second(p); }
    let here = stays(p);
    if here < 1e-5 { return second(p); }
    if here > 1.0 - 1e-5 { return original(p); }
    let rise = here - vec2f(stays(p - vec2f(u.scale, 0.0)), stays(p - vec2f(0.0, u.scale)));
    let n = normalize(vec3f(14.25 * rise, 1.0));
    // A box of the picture from where the slope moves it, half as long as it is moved.
    let moved = n.xy * value(5u) * u.scale;
    let side = 0.25 * abs(moved);
    let at = p + moved + side;
    var c = mean(input_tex, u.images[0], vec4f(u.layer), at, side + 0.5) * here;
    if has(0u) {
        let img = u.images[1];
        let place = vec4f(img.origin, img.origin + vec2f(img.size) / img.scale);
        c += mean(map_a, img, place, at, side + 0.5) * (1.0 - here);
    }
    let light = normalize(vec3f(-1.0, -1.0, min(6.0, 0.5 + 0.2 * value(4u))));
    let shine = 0.93 * pow(max(0.0, 2.0 * dot(n, light) * n.z - light.z), 128.0);
    let alpha = min(c.a, 1.0);
    return vec4f(mix(c.rgb, vec3f(1.0), shine) * alpha, alpha);
}
