// CC Twister as AE 26.2.1: across Axis the layer is turned about a line through
// Center, first at the end Axis comes from, half a turn over all of its height.
fn twist(p: vec2f, t: f32) -> vec4f {
    if t <= 0.0 { return original(p); }
    if t >= 1.0 { return reveal(p); }
    let a = radians(value(5u));
    // 0° is up, turning clockwise.
    let axis = vec2f(sin(a), -cos(a));
    let across = vec2f(-axis.y, axis.x);
    let size = vec2f(u.layer.zw - u.layer.xy);
    // (By the pixels' corners.)
    let at = p - 0.5;
    let along = dot(at - 0.5 * vec2f(u.layer.xy + u.layer.zw), axis) / dot(abs(axis), size) + 0.5;
    let turned = cos(3.14159265 * clamp(2.0 * t - along, 0.0, 1.0));
    let narrow = abs(turned);
    if narrow < 0.0005 { return vec4f(0.0); }
    let from_center = at - u.values[4].xy;
    let aside = dot(from_center, across);
    let q = p + across * aside * (1.0 / narrow - 1.0);
    // The mean of what is squeezed into the pixel, a box of 2 / narrow - 1 pixels: of
    // samples between pixels, which are soft themselves.
    let box = 2.0 / narrow - 1.0;
    let width = sqrt(max(box * box - 2.0, 0.0));
    let taps = min(i32(ceil(width)) + 1, 32);
    var c = vec4f(0.0);
    for (var i = 0; i < taps; i++) {
        let spot = q + across * width * ((f32(i) + 0.5) / f32(taps) - 0.5);
        if turned < 0.0 { c += reveal(spot); } else { c += original(spot); }
    }
    c /= f32(taps);
    if !enabled(3u) { return c; }
    // Shading: the side turned away is darker, the other lighter; three times as much
    // on the front as on the back, the lighter one the other way around.
    let front = turned >= 0.0;
    let shade = (1.0 - narrow) * 2.0 * aside / max(dot(abs(across), size), 1.0);
    if shade < 0.0 {
        return vec4f(c.rgb * max(1.0 + shade * select(1.0, 3.0, front), 0.0), c.a);
    }
    let light = min(shade * select(3.0, 1.0, front), 1.0);
    return vec4f(mix(c.rgb, vec3f(c.a), light), c.a);
}
fn evaluate(p: vec2f) -> vec4f { return twist(p, value(2u)); }
