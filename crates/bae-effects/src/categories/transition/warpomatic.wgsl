// As CC WarpoMatic of AE 26.2.1. Both layers flow along the slope of what their
// brightness (the mean of red, green and blue, after Smoothness) comes to
// together: this one more and more, the other less and less, into place. The other
// is stretched to this one's size.
fn stretched(p: vec2f, img: FxImage) -> vec2f {
    let share = (p - vec2f(u.layer.xy)) / max(vec2f(u.layer.zw - u.layer.xy), vec2f(1.0));
    return img.origin + share * vec2f(img.size) / img.scale;
}
fn mean(c: vec4f) -> f32 {
    return dot(c.rgb, vec3f(1.0 / 3.0));
}
fn reactor(at: vec2f) -> f32 {
    // (Beside the layer it goes on as at its edge.)
    let p = clamp(at, vec2f(u.layer.xy) + 0.5, vec2f(u.layer.zw) - 0.5);
    let a = mean(aux_b(p));
    var b = 0.0;
    if has(2u) { b = mean(aux_c(stretched(p, u.images[3]))); }
    switch u32(value(3u)) {
        case 2u: { return 2.0 * abs(a - b); }
        case 3u: { return a - b; }
        case 4u: { return 2.0 * (a - b) * (a - b); }
        default: { return a + b; }
    }
}
// Mirrored at the layer's first pixel and at its last but one, as Flo Motion.
fn within(p: vec2f) -> vec2f {
    let origin = vec2f(u.layer.xy);
    let last = max(vec2f(u.layer.zw - u.layer.xy) - 2.0, vec2f(1.0));
    let at = abs(p - 0.5 - origin) % (2.0 * last);
    return origin + last - abs(last - at) + 0.5;
}
fn second(p: vec2f) -> vec4f {
    if !has(0u) { return vec4f(0.0); }
    return fx_bilinear(map_a, u.images[1], stretched(p, u.images[1]), false);
}
fn warp(p: vec2f, t: f32) -> vec4f {
    if t <= 0.0 { return original(p); }
    if t >= 1.0 { return second(p); }
    // (Over some pixels: the blurred layers may be half floats.)
    let d = max(f32(u.index), 1.0);
    var slope = vec2f(reactor(p + vec2f(d, 0.0)) - reactor(p - vec2f(d, 0.0)),
        reactor(p + vec2f(0.0, d)) - reactor(p - vec2f(0.0, d))) / d;
    if value(6u) == 3.0 { slope = vec2f(-slope.y, slope.x); }
    let flow = slope * value(5u) * 50.0 * u.scale * u.scale;
    let gone = smoothstep(0.0, 1.0, t);
    let width = value(7u) * 0.005;
    let blend = smoothstep(0.5 - width, 0.5 + width, t);
    let away = select(flow, -flow, value(6u) == 2.0);
    return mix(original(within(p + gone * away)), second(within(p - (1.0 - gone) * flow)), blend);
}
fn evaluate(p: vec2f) -> vec4f { return warp(p, value(1u) * 0.01); }
