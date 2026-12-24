// As CC Time Blend's plug-in: a blend with nothing.
fn evaluate(p: vec2f) -> vec4f {
    let input = fx_sample(input_tex, u.images[0], p, false);
    let weight = saturate(value(2u + u.stage));
    if value(1u + u.stage) == 1. { return input * (1. - sqrt(weight)); }
    // Classic takes its color twice.
    let rest = 1. - weight;
    return vec4f(input.rgb * rest, input.a) * rest;
}
