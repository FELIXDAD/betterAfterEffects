// Advanced Spill Suppressor. Standard, as AE 26.2.1: green comes down to the mean of
// red and blue, or blue to that of red and green where the layer has at least as
// much blue as green (its mean colour is in map_a).
fn standard(rgb: vec3f) -> vec3f {
    let all = fx_load(map_a, u.images[1], vec2i(0), true).rgb;
    if all.g > all.b { return vec3f(rgb.r, min(rgb.g, 0.5 * (rgb.r + rgb.b)), rgb.b); }
    return vec3f(rgb.rg, min(rgb.b, 0.5 * (rgb.r + rgb.g)));
}

fn ultra(rgb: vec3f) -> vec3f {
    let key = u.values[3].rgb;
    let hi = max(key.r, max(key.g, key.b));
    let lo = min(key.r, min(key.g, key.b));
    let axis = (key - lo) / max(hi - lo, 1e-6);
    let peak = dot(rgb, axis) / max(dot(axis, axis), 1e-6);
    let complement = vec3f(1.0) - axis;
    let other = dot(rgb, complement) / max(dot(complement, complement), 1e-6);
    let excess = max(0.0, peak - other);
    let cutoff = (1.0 - value(4u) * 0.01) * (1.0 - value(6u) * 0.01);
    let spill = max(0.0, excess - cutoff) * value(5u) * 0.02;
    let corrected = rgb + spill * (complement - axis * value(7u) * 0.008);
    return corrected
        + dot(rgb - corrected, vec3f(0.299, 0.587, 0.114)) * value(8u) * 0.01;
}

fn evaluate(p: vec2f) -> vec4f {
    let c = fx_sample(input_tex, u.images[0], p, true);
    var rgb = c.rgb;
    if value(1u) == 2.0 { rgb = ultra(rgb); } else { rgb = standard(rgb); }
    return output(mix(c.rgb, rgb, value(200u)), c.a);
}
