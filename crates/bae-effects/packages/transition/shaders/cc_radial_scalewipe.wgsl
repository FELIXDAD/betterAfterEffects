// As CC Radial ScaleWipe of AE 26.2.1: from the edge of a growing hole the layer
// comes out of the center, back in its place at 1.3 of the hole's radius. In
// reverse it stays up to the radius of what is left and is drawn in from there on.
// Both curves are read off AE's pictures: what of its distance from the center a
// point is sampled at, every 0.02 radii from the edge.
fn scalewipe_pull(at: f32, reverse: bool) -> f32 {
    var out = array<f32, 17>(0.0, 0.1129, 0.2164, 0.3181, 0.4154, 0.5058, 0.5899, 0.6687,
        0.7386, 0.8015, 0.8579, 0.9036, 0.9424, 0.9715, 0.9908, 0.9994, 1.0);
    var back = array<f32, 17>(1.0, 0.9966, 0.9868, 0.9696, 0.9444, 0.9118, 0.8706, 0.8201,
        0.7611, 0.6926, 0.6117, 0.5247, 0.4233, 0.3088, 0.1858, 0.05, 0.0);
    let x = clamp(at * 50.0, 0.0, 15.999);
    let i = u32(x);
    let f = x - f32(i);
    if reverse { return mix(back[i], back[i + 1u], f); }
    return mix(out[i], out[i + 1u], f);
}

@compute @workgroup_size(8, 8)
fn cc_radial_scalewipe(@builtin(global_invocation_id) id: vec3u) {
    let p = bae_target_pixel(id);
    if !bae_in_target(p) { return; }
    let t = params.completion;
    if t <= 0.0 {
        bae_store(p, bae_depth_clamp(bae_premultiply(bae_input_straight(bae_load_input(p)))));
        return;
    }
    if t >= 1.0 { bae_store(p, vec4f(0.0)); return; }
    let reverse = params.reverse_transition != 0u;
    let extent = max(abs(params.center - vec2f(frame.layer_bounds.min)),
        abs(vec2f(frame.layer_bounds.max) - params.center));
    let radius = max(length(extent) * select(t, 1.0 - t, reverse), 0.0001);
    // (From the pixel's corner, as Light Wipe.)
    let d = vec2f(p) - params.center;
    let r = length(d);
    let there = select(r - radius, (radius - r / 1.3) + 0.6, reverse) * 0.70710678;
    if there <= 0.0 { bae_store(p, vec4f(0.0)); return; }
    let pull = scalewipe_pull(r / radius - 1.0, reverse);
    let c = bae_premultiply(bae_input_straight(bae_sample_input(params.center + d * pull + 0.5)));
    bae_store(p, bae_depth_clamp(c * min(there, 1.0)));
}
