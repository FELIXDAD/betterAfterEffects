// As CC Glass Wipe of AE 26.2.1. What is bright in the Gradient Layer goes first. The
// border, two boxes of Softness and three quarters of it wide to each side, is a
// slope of glass: both layers are seen displaced along it, and it shines where it
// faces the upper left. All layers are stretched to this one's size.
fn stretched(p: vec2f, img: FxImage) -> vec2f {
    let share = (p - vec2f(u.layer.xy)) / max(vec2f(u.layer.zw - u.layer.xy), vec2f(1.0));
    return img.origin + share * vec2f(img.size) / img.scale;
}
fn within(p: vec2f) -> vec2f {
    return clamp(p, vec2f(u.layer.xy) + 0.5, vec2f(u.layer.zw) - 0.5);
}

// First pass: what is not gone yet.
fn edge(p: vec2f) -> vec4f {
    var bright = 0.0;
    if has(0u) { bright = dot(aux_a(stretched(p, u.images[1])).rgb, vec3f(1.0 / 3.0)); }
    return vec4f(vec3f(select(0.0, 1.0, bright <= 1.0 - value(1u) * 0.01)), 1.0);
}

fn first(p: vec2f) -> vec4f {
    return original(within(p));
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
    let d = 8.0 * u.scale;
    let slope = vec2f(stays(p + vec2f(d, 0.0)) - stays(p - vec2f(d, 0.0)),
        stays(p + vec2f(0.0, d)) - stays(p - vec2f(0.0, d)));
    let at = p + slope * value(5u) * 0.63 * u.scale;
    let c = mix(second(at), first(at), stays(p));
    let facing = slope * value(4u) / 16.0 + 0.14;
    let shine = 0.93 * exp(-dot(facing, facing) / (2.0 * 0.035 * 0.035));
    return vec4f(mix(c.rgb, vec3f(c.a), shine), c.a);
}
