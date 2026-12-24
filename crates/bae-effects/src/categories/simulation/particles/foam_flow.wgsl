// The flow map below Foam's circles: how light it is, two thirds as strong, on a third of white.
fn evaluate(p: vec2f) -> vec4f {
    let size = max(vec2f(1.), vec2f(u.layer.zw - u.layer.xy));
    let zoom = value(46u) * max(0.001, value(48u));
    let on = (p - vec2f(u.layer.xy)) / size;
    let uv = select(on, (on - 0.5) / max(zoom, 1e-6) + 0.5, value(68u) != 2.);
    if any(uv < vec2f(0.)) || any(uv > vec2f(1.)) { return vec4f(0.); }
    let at = u.images[1].origin + uv * vec2f(u.images[1].size) / u.images[1].scale;
    let map = fx_bilinear(map_a, u.images[1], at, false);
    return gray((1. + map.r + map.g) / 3.);
}
