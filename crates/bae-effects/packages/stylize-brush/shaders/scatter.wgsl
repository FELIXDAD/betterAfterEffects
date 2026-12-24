// As in After Effects 26.2.1: a pixel is one a whole number of pixels away, each way by a
// normal distribution of its own that widens with the amount to the power of 0.7; what
// would come from outside the layer is mirrored at its edge.

// Two random numbers of a pixel, in 0..1 without the ends (pcg2d).
fn scatter_random(p: vec2i, seed: u32) -> vec2f {
    var v = (bitcast<vec2u>(p) + vec2u(317u, 197u) * seed) * 1664525u + 1013904223u;
    for (var i = 0; i < 2; i++) {
        v.x += v.y * 1664525u;
        v.y += v.x * 1664525u;
        v ^= v >> vec2u(16u);
    }
    return (vec2f(v >> vec2u(9u)) + 0.5) / 8388608.0;
}

@compute @workgroup_size(8, 8)
fn scatter(@builtin(global_invocation_id) id: vec3u) {
    let p = bae_target_pixel(id);
    if !bae_in_target(p) {
        return;
    }
    // Another picture in every frame only where that is asked for.
    let seed = select(0u, bitcast<u32>(frame.frame_index) + 1u, params.scatter_randomness != 0u);
    let u = scatter_random(p, seed);
    // (Four times the width at most: the manifest says how far it reads.)
    let far = min(sqrt(-2.0 * log(u.x)), 4.0) * 0.4 * pow(params.scatter_amount, 0.7);
    let turn = 6.283185307 * u.y;
    var by = vec2i(round(bae_scale(far) * vec2f(cos(turn), sin(turn))));
    if params.grain == 2u {
        by.y = 0;
    } else if params.grain == 3u {
        by.x = 0;
    }
    let layer = frame.layer_bounds;
    var source = p + by;
    source = select(source, 2 * layer.min - 1 - source, source < layer.min);
    source = select(source, 2 * layer.max - 1 - source, source >= layer.max);
    bae_store(p, bae_depth_clamp(bae_load_input(clamp(source, layer.min, layer.max - 1))));
}
