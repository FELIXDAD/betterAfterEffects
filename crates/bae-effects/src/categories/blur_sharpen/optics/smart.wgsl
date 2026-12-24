// Smart Blur as in AE 26.2.1: what is no steeper than the threshold allows is flattened as if
// it were alone; a steeper step between two pixels stays, and nothing goes past it.
fn steep(a: vec3f, b: vec3f) -> bool {
    return any(abs(a - b) > vec3f(1.6 * value(2) / (255. * sqrt(max(value(1), 0.1)))));
}
fn within(q: vec2f) -> bool { return all(q > vec2f(u.layer.xy)) && all(q < vec2f(u.layer.zw)); }
fn line(p: vec2f) -> vec4f {
    let step = select(vec2f(1., 0.), vec2f(0., 1.), u.index == 1u);
    // AE's gets wider ever more slowly.
    let deviation = max(1.2 + 1.05 * log(max(value(1), 0.1)), 0.3) * u.scale;
    let taps = clamp(i32(ceil(2.8 * deviation)), 1, 20);
    var sum = fx_bilinear(map_a, u.images[1], p, false);
    let whole = sum.w;
    for (var side = -1; side <= 1; side += 2) {
        var last = src(p);
        for (var i = 1; i <= taps; i++) {
            let q = p + f32(i * side) * step;
            let here = src(q);
            if !within(q) || here.w <= 0. || steep(here.rgb, last.rgb) { break; }
            sum += exp(-0.5 * f32(i * i) / (deviation * deviation)) * fx_bilinear(map_a, u.images[1], q, false);
            last = here;
        }
    }
    return sum * (whole / max(sum.w, 1e-6));
}
fn evaluate(p: vec2f) -> vec4f {
    if u.stage == 0u { return line(p); }
    let c = src(p);
    let blurred = fx_bilinear(map_a, u.images[1], p, false);
    let rgb = select(c.rgb, blurred.rgb / max(blurred.w, 1e-6), blurred.w > 0.);
    let mode = u32(value(3));
    if mode < 2u { return output(rgb, c.a); }
    // An edge is the pixel before a step to the right or down. The last ones of the picture
    // have none after them: Edge Only leaves them as they are.
    let after = p + vec2f(1.);
    let last = !within(after);
    let edge = !last && (steep(c.rgb, src(vec2f(after.x, p.y)).rgb) || steep(c.rgb, src(vec2f(p.x, after.y)).rgb));
    if mode == 3u { return output(select(rgb, vec3f(1.), edge), c.a); }
    return output(select(vec3f(f32(edge)), c.rgb, last), c.a);
}
