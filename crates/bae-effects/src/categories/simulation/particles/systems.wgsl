// CC Particle Systems II (AE 26.2.1): where a particle is at an age, and how it looks.
// Its shapes are drawn in shapes.wgsl.
const SHAPE_LINE = 20.;
const SHAPE_WEDGE = 48.;

// `age` in seconds. Everything is measured by the layer's diagonal.
fn system_at(id: u32, birth: f32, age: f32) -> vec2f {
    let q = noise3(hash(id));
    let r = noise3(hash(id) + 3u);
    let whole = length(cfg.size);
    let theta = TAU * q.x;
    let any = vec2f(cos(theta), sin(theta));
    let disc = any * sqrt(q.y);
    let extra = f(15);
    let gravity = f(12);
    // Born anywhere in an ellipse.
    let around = TAU * r.x;
    var at = emitter_at(birth, pt(4)) + vec2f(cos(around), sin(around)) * sqrt(r.y) * vec2f(f(5), f(6)) * .005 * whole;
    var way = disc;
    var fall = 1.;
    // What turns turns less and less.
    let slowed = 1. + 1.9 * extra * age;
    let turn = 11.6 * age / select(slowed, .01, abs(slowed) < .01);
    switch u32(f(9)) {
        case 2u: { way = any * (.32 + .55 * sqrt(q.y) + .08 * sin(5. * theta)); }
        case 3u, 4u: { way = rot(disc, turn * select(1., 2. * q.z - 1., u32(f(9)) == 4u)); }
        // Up, while it goes round in a circle seen from the side, as wide as Gravity has it.
        case 5u: {
            way = vec2f(0., -.53 - .03 * q.y);
            let wide = sign(gravity) * pow(abs(gravity), .9) * age * age / (1. + .33 * age);
            at.x += .98 * whole * wide * cos(theta + turn);
            fall = 0.;
        }
        case 6u: {
            // It drifts up, and swings wider and wider the older it is, whatever else.
            way = .126 * disc - vec2f(0., .063);
            at.x += whole * extra * (.075 + .05 * q.z) * age * sin(5.74 * age + TAU * r.z);
            fall = -1.;
        }
        case 8u, 9u: {
            let side = radians(90.) * extra * (2. * q.x - 1.) + radians(f(14));
            way = vec2f(sin(side), -cos(side)) * select(sqrt(q.y), 1., u32(f(9)) == 9u);
        }
        case 11u: { way = .25 * extra * disc; }
        default: {}
    }
    // Resistance takes the speed, and holds what falls.
    var gone = age;
    var fallen = .5 * age * (age + cfg.moment);
    if f(13) > .001 {
        let drag = .2 * pow(f(13), .82);
        gone = (1. - exp(-drag * age)) / drag;
        fallen = (age - gone) / drag;
    }
    at += way * f(10) * .517 * whole * gone;
    at.y += fall * gravity * .9 * whole * fallen;
    return at;
}

// How much of its colour is there at `a` of its life.
fn system_opacity(id: u32, a: f32) -> f32 {
    switch u32(f(22)) {
        case 2u: { return min(1., 3. * (1. - a)); }
        case 3u: { return 1. - a; }
        case 4u: { return a; }
        case 5u: {
            let early = 1. - min(1., 4. * a);
            return min(1. - early * early, (1. - a) / .75);
        }
        case 6u: {
            let q = noise3(hash(id) + 9u);
            return .5 + .5 * sin(TAU * (q.x + a * (2. + 2. * q.y)));
        }
        default: { return 1.; }
    }
}

fn system_particle(birth: Birth, age: f32) -> Sprite {
    let a = clamp(age / max(.000001, birth.life), 0., 1.);
    let q = noise3(hash(birth.id) + 6u);
    var at = system_at(birth.id, birth.time, age);
    // What the producer's own speed gives it.
    if cfg.history.x > 1u && f(11) != 0. {
        let from_ = emitter_at(birth.time - .02, pt(4));
        let to = emitter_at(birth.time + .02, pt(4));
        at += (to - from_) / .04 * f(11) * .01 * age;
    }
    // (AE counts places from the middle of the first pixel.)
    at += .5;
    let size = max(0., mix(f(19), f(20), a) * (1. + f(21) * (2. * q.x - 1.))) * length(cfg.size) / 30.;
    let kind = u32(f(18));
    let born = emitter_at(birth.time, pt(4));
    let src = straight(source_at(born));
    let map = u32(f(24));
    let from_color = select(rgb(25), src.rgb, map == 2u || map == 4u);
    let to_color = select(rgb(26), src.rgb, map >= 3u);
    var opacity = f(23) * system_opacity(birth.id, a);
    if f(29) > 0. { opacity *= src.a; }
    let color = vec4f(mix(from_color, to_color, a), opacity);
    if kind == 1u || kind == 9u {
        // As far as it went in a frame: a line, or a wedge with its point ahead.
        let back = system_at(birth.id, birth.time, max(0., age - cfg.moment)) - system_at(birth.id, birth.time, age);
        let long = length(back);
        let angle = atan2(back.y, select(back.x, .001, abs(back.x) < .001));
        if kind == 1u {
            return sprite(at + .5 * back, vec2f(.5 * max(long, .84) + 1., 1.5), angle, SHAPE_LINE, color);
        }
        // (The longer, the wider.)
        let wide = 6. * size * long / length(cfg.size);
        return sprite(at + .5 * back, vec2f(.5 * long + 1., wide + 1.), angle, SHAPE_WEDGE, color);
    }
    // 2 to 7 are flat, 10 to 15 solid, 17 to 21 lenses: how far past its radius each goes.
    let reach = size * select(select(1., 1.75, kind >= 10u && kind <= 15u), 2., kind == 2u) + 1.;
    var result = sprite(at, vec2f(reach), 0., 20. + f32(kind), color);
    if kind >= 10u && kind <= 15u {
        // It turns about three axes.
        let turn = noise3(hash(birth.id) + 12u);
        let speed = noise3(hash(birth.id) + 15u) - .5;
        let angles = TAU * turn + 4. * speed * age;
        result.y = vec4f(result.y.xy, angles.xy);
        result.brush = vec4f(0., 0., result.brush.z, angles.z);
    } else if kind >= 17u {
        result.y = vec4f(result.y.xy, at);
    }
    return result;
}
