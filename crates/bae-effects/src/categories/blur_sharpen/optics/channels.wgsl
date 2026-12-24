// Channel Blur: a pixel and two to each side, along a line (`stage` 0; `index` 1: down), or
// each colour from its own picture (1).
fn at_edges(p: vec2f) -> vec4f {
    var q = p;
    if enabled(5) { q = clamp(p, vec2f(u.layer.xy) + 0.5, vec2f(u.layer.zw) - 0.5); }
    return fx_bilinear(input_tex, u.images[0], q, false);
}
fn evaluate(p: vec2f) -> vec4f {
    if u.stage == 0u {
        let step = select(vec2f(1., 0.), vec2f(0., 1.), u.index == 1u);
        let w = u.values[232].xyz;
        return w.x * at_edges(p) + w.y * (at_edges(p - step) + at_edges(p + step))
            + w.z * (at_edges(p - 2. * step) + at_edges(p + 2. * step));
    }
    let own = fx_bilinear(input_tex, u.images[0], p, false);
    // Which picture has which colour, two bits each: 0 the one that is not blurred.
    let red = vec4f(own.r, fx_bilinear(map_a, u.images[1], p, false).r, fx_bilinear(map_b, u.images[2], p, false).r, fx_bilinear(map_c, u.images[3], p, false).r);
    let green = vec4f(own.g, fx_bilinear(map_a, u.images[1], p, false).g, fx_bilinear(map_b, u.images[2], p, false).g, fx_bilinear(map_c, u.images[3], p, false).g);
    let blue = vec4f(own.b, fx_bilinear(map_a, u.images[1], p, false).b, fx_bilinear(map_b, u.images[2], p, false).b, fx_bilinear(map_c, u.images[3], p, false).b);
    // (No colour is brighter than its alpha lets it, but in 32 bpc.)
    return fx_stored(vec4f(red[u.index & 3u], green[(u.index >> 2u) & 3u], blue[(u.index >> 4u) & 3u], own.a), u.store);
}
