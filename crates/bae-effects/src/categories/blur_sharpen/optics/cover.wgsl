// The colours of a picture at another alpha, the one of `map_a`.
fn evaluate(p: vec2f) -> vec4f {
    let alpha = fx_bilinear(map_a, u.images[1], p, false).a;
    return vec4f(src(p).rgb * alpha, alpha);
}
