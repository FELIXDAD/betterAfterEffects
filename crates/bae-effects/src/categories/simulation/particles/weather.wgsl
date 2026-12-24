// CC Rainfall and CC Snowfall (AE 26.2.1): drops anywhere in a space behind the layer, as
// far as the layer is wide from the eye and Scene Depth deep. The space is a box that is
// just wide enough at its far end; what falls out of it below comes in above.
const SHAPE_DROP = 49.;
const SHAPE_CLEAR_DROP = 50.;

fn falling(id: u32, t: f32) -> Sprite {
    let rain = cfg.kind == RAIN;
    let q = noise3(hash(id));
    let r = noise3(hash(id) + 3u);
    let s = noise3(hash(id) + 6u);
    let eye = cfg.size.x;
    // The obsolete CC Rain and CC Snow: four times as deep as the eye is far, falling as
    // the layer is large, and no snow that is drawn out.
    let old = f(143) > 0.;
    let depth = max(1., select(select(f(4), f(3), rain), 4. * eye, old));
    let z = q.z * depth;
    let near = eye / (eye + z);
    let box_ = cfg.size * (1. + depth / eye);
    // Its way: down, with the wind, and up to half of Spread to either side.
    let speed = select(f(5) * (1. + (r.x - .5) * f(6) * .02), f(4), rain);
    let wind = select(f(7), f(5), rain) * (1. + (r.y - .5) * select(f(8), f(6), rain) * .02);
    let way = rot(vec2f(wind, speed), radians((r.z - .5) * select(f(9), f(7), rain)))
        * select(1., length(cfg.size) / 734.3, old);
    var at = (q.xy - .5) * box_ + way * t + select(pt(28), pt(19), rain) - .5 * cfg.size;
    var size = f(2);
    if !rain {
        var phase = TAU * (s.y + t * f(13) * (1. + (s.z - .5) * f(14) * .02));
        if f(15) > 0. { phase += sin(t * .61 + q.y * TAU); }
        at.x += sin(phase) * f(11) * (1. + (s.x - .5) * f(12) * .02);
        // Flat ones turn, and show less of themselves for a while.
        size *= (1. + (s.x - .5) * f(3) * .02) * (1. - f(16) * .01 * (.6 + .4 * sin(phase * .7 + q.x * TAU)));
    }
    at = (fract(at / box_ + .5) - .5) * box_;
    let ground = .005 * select(f(29), f(20), rain) * box_.y;
    var there = f32(at.y < ground);
    let seen = .5 * cfg.size + at * near;
    // Those behind the layer show where it is clear.
    if z > .01 * select(f(30), f(21), rain) * depth || z > f(144) * depth {
        there *= 1. - source_at(clamp(seen, vec2f(.5), cfg.size - .5)).a;
    }
    // It is drawn as far as it went in a frame, no thinner than a pixel to each side.
    let back = -cfg.moment * way * near * select(1., 0., old && !rain);
    let radius = max(0., size) * near;
    let wide = max(radius, 1.);
    let reach = select(vec2f(f(22), f(23)), vec2f(f(12), f(13)), rain);
    // The layer round about, as large as the spread is.
    var mean = vec4f(0.);
    for (var i = 0u; i < 16u; i++) {
        let tap = (vec2f(f32(i & 3u), f32(i >> 2u)) - 1.5) * .25;
        mean += source_at(clamp(seen + tap * .6 * reach, vec2f(.5), cfg.size - .5));
    }
    let src = straight(mean / 16.);
    let influence = saturate(select(f(21), f(11), rain) * .01 * src.a);
    let color = select(rgb(18), rgb(8), rain) * mix(vec3f(1.), src.rgb, influence);
    let opacity = select(f(19), f(9), rain) * .01 * min(1., radius) * there;
    let clear = rain && f(18) == 1.;
    return sprite(seen + .5 * back, vec2f(.5 * length(back) + wide, wide), atan2(back.y, select(back.x, .001, abs(back.x) < .001)),
        select(SHAPE_DROP, SHAPE_CLEAR_DROP, clear), vec4f(color, opacity));
}

// CC Bubbles (AE 26.2.1): lenses in a space like that of the rain, rising. `SHAPE_BUBBLE` and
// the nine after it: Shading Type, and those of a Metal reflection.
const SHAPE_BUBBLE = 60.;

fn bubble(id: u32, t: f32) -> Sprite {
    let q = noise3(hash(id));
    let r = noise3(hash(id) + 3u);
    let near = 1. / (.75 + 1.38 * q.z);
    let box_ = cfg.size * 3.08;
    var at = (q.xy - .5) * box_;
    at.y -= 197. * f(2) * t;
    at = (fract(at / box_ + .5) - .5) * box_;
    at.x += 1.45 * f(3) * cos(TAU * (f(4) * t + r.x));
    let seen = .5 * cfg.size + at * near;
    let radius = 12.8 * max(0., f(5)) * near;
    let look = clamp(f(7), 1., 5.) - 1. + 5. * f32(f(6) == 2.);
    var result = sprite(seen, vec2f(radius + 1.), 0., SHAPE_BUBBLE + look, vec4f(1.));
    result.y = vec4f(result.y.xy, seen);
    return result;
}
