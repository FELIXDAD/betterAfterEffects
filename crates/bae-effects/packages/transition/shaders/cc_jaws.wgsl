// As CC Jaws of AE 26.2.1: a band opens along a toothed line through the center.
// Height is how high the teeth are, Width how wide half a period, both in percent
// of the layer's width.
fn jaws_stays(off: f32, slope: f32, t: f32) -> f32 {
    return saturate(0.5 - 0.5 * t + off * slope);
}

fn cc_jaws(input_color: vec4f, px: BaePixel) -> vec4f {
    let src = bae_premultiply(bae_input_straight(input_color));
    let t = clamp(params.completion, 0.0, 1.0);
    if t <= 0.0 { return src; }
    if t >= 1.0 { return vec4f(0.0); }
    let size = vec2f(frame.layer_bounds.max - frame.layer_bounds.min);
    let extent = max(abs(params.center - vec2f(frame.layer_bounds.min)),
        abs(vec2f(frame.layer_bounds.max) - params.center));
    let a = radians(params.direction);
    let c = cos(a);
    let s = sin(a);
    // (From the pixel's corner.)
    let d = vec2f(px.pos) - params.center;
    let p = vec2f(c * d.x + s * d.y, c * d.y - s * d.x);
    let high = params.height * size.x * 0.5;
    let period = max(params.width * 0.02 * size.x, 0.001);
    let open = t * (extent.x * abs(s) + extent.y * abs(c) + high);
    let phase = fract(p.x / period);
    // From -1 at 0 to 1 at half a period.
    let ridge = 1.0 - 4.0 * abs(phase - 0.5);
    let steep = 4.0 * high / period;
    var stays = 0.0;
    switch params.shape {
        case 2u: {
            let off = abs(p.y - high * clamp(3.0 * ridge, -1.0, 1.0)) - open;
            let sloped = abs(3.0 * ridge) < 1.0;
            stays = jaws_stays(off, 0.6667 / length(vec2f(1.0, select(0.0, 3.0 * steep, sloped))), t);
        }
        case 3u: {
            let q = fract((p.x - 0.5) / period);
            let half_way = fract(2.0 * q) * 0.5;
            let wall = 0.5 + min(half_way, 0.5 - half_way) * period / 3.0;
            let lower = saturate(select(1.0 - wall, wall, q < 0.5));
            stays = mix(jaws_stays(abs(p.y + high) - open, 0.6667, t),
                jaws_stays(abs(p.y - high) - open, 0.6667, t), lower);
        }
        case 4u: {
            let turn = phase * 6.2831853;
            let slope = high * 6.2831853 / period * sin(turn);
            stays = jaws_stays(abs(p.y - high * cos(turn)) - open, 1.0 / length(vec2f(1.0, slope)), t);
        }
        default: {
            stays = jaws_stays(abs(p.y - high * ridge) - open, 1.0 / length(vec2f(1.0, steep)), t);
        }
    }
    return src * stays;
}
