// Before and after the sums of lens_sums.wgsl.
fn light(c: vec4f) -> vec3f {
    var rgb = c.rgb;
    if enabled(22) { rgb = sign(rgb) * pow(abs(rgb), vec3f(2.2)); }
    let luma = fx_luma(rgb);
    let gain = max(0., luma - value(18)) * value(17) * 0.05;
    return (rgb + gain * mix(vec3f(1.), rgb / max(luma, 0.001), value(19) * 0.01)) * c.a;
}
// How large the outline is here, of its largest: the map's distance from the focal one.
fn blurred(p: vec2f) -> f32 {
    let layer_size = vec2f(u.layer.zw - u.layer.xy);
    let size = vec2f(u.images[1].size) / u.images[1].scale;
    let xy = p - vec2f(u.layer.xy);
    let uv = select(xy - 0.5 * (layer_size - size), xy * size / max(layer_size, vec2f(1.)), value(12) == 2.);
    let map = aux_a(u.images[1].origin + uv);
    var depth = fx_luma(map.rgb);
    if value(11) > 1. { depth = map[u32(value(11)) - 2u]; }
    if enabled(14) { depth = 1. - depth; }
    let focal = value(13);
    return abs(saturate(depth) - focal) / max(max(focal, 1. - focal), 0.5);
}
fn evaluate(p: vec2f) -> vec4f {
    switch u.stage {
        case 0u: { let c = src(p); return vec4f(light(c), c.a); }
        case 1u: { return vec4f(blurred(p), 0., 0., 1.); }
        default: {
            let c = fx_bilinear(map_a, u.images[1], p, false);
            var rgb = c.rgb / max(c.a, 1e-6);
            if enabled(22) { rgb = sign(rgb) * pow(abs(rgb), vec3f(1. / 2.2)); }
            return output(rgb, c.a);
        }
    }
}
