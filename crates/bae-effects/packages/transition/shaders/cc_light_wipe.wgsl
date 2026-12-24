// As AE's plug-in: Completion opens a ring, a square or a pair of doors as far as
// the layer's farthest corner. Past its edge every ray has one color, the light's
// or the layer's at the edge, and fades with the distance from there.
@compute @workgroup_size(8, 8)
fn cc_light_wipe(@builtin(global_invocation_id) id: vec3u) {
    let p = bae_target_pixel(id);
    if !bae_in_target(p) { return; }
    let src = bae_premultiply(bae_input_straight(bae_load_input(p)));
    let t = clamp(params.completion * 0.01, 0.0, 1.0);
    let reverse = params.reverse_transition != 0u;
    if t <= 0.0 { bae_store(p, bae_depth_clamp(src)); return; }
    if t >= 1.0 { bae_store(p, vec4f(0.0)); return; }
    let extent = max(abs(params.center - vec2f(frame.layer_bounds.min)),
        abs(vec2f(frame.layer_bounds.max) - params.center));
    let d = vec2f(p) - params.center;
    let a = radians(params.direction);
    let c = cos(a);
    let s = sin(a);
    let local = abs(vec2f(c * d.x + s * d.y, c * d.y - s * d.x));
    var dist = length(d);
    var farthest = length(extent);
    if params.shape == 1u {
        dist = local.y;
        farthest = extent.x * abs(s) + extent.y * abs(c);
    }
    if params.shape == 3u { dist = max(local.x, local.y); }
    let edge = farthest * select(t, 1.0 - t, reverse);
    let inward = edge / max(dist, 0.0001);
    let gain = inward * params.intensity * 0.01;
    let at = params.center + d * inward + 0.5;
    let seen = bae_premultiply(bae_input_straight(bae_sample_input(at)));
    let strength = min(seen.a * gain, 1.0);
    // (No brighter than itself, however intense.)
    var color = params.color.rgb;
    if params.color_from_source != 0u { color = bae_unpremultiply(seen).rgb; }
    let light = vec4f(color * strength, strength);
    let past = (dist - edge) * 0.70710678;
    var out = (src + light * vec4f(1.0, 1.0, 1.0, 1.0 - src.a)) * clamp(1.0 + past, 0.0, 1.0);
    if reverse { out = mix(light, src, clamp(1.0 - past, 0.0, 1.0)); }
    bae_store(p, bae_depth_clamp(out));
}
