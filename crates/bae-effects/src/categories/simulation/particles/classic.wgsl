// CC PS LE Classic and CC PS Classic (AE 26.2.1): the ancestors of CC Particle Systems II.
// Theirs are the same animations, each with a look of its own; CC PS Classic is born all over
// the layer. Everything is measured by the layer's diagonal.
const CLASSIC = 18u;
const CLASSIC_LE = 19u;
// Those of CC PS Classic in the order of the other's menu; 23 and 24 it has alone.
const CLASSIC_MODES = array(1u, 2u, 3u, 4u, 5u, 6u, 7u, 8u, 9u, 11u, 0u, 23u, 15u, 17u, 18u, 16u, 20u, 24u);
const SHAPE_TEAR = 46.;

// Where it is after `age` seconds, from where it was born. Turbulence is what an animation
// makes of it: how wide it swings, turns, is held back or thrown.
fn classic_way(mode: u32, id: u32, age: f32, base: u32) -> vec2f {
    let le = base == 3u;
    let q = noise3(hash(id));
    let r = noise3(hash(id) + 4u);
    let velocity = f(base + 1u);
    let gravity = f(base + 4u);
    let turbulence = f(base + 5u);
    let theta = TAU * q.x;
    let disc = vec2f(cos(theta), sin(theta)) * sqrt(q.y);
    var way = .235 * velocity * age * disc;
    // (What is born all over falls faster.)
    var falls = select(.21, .12, le);
    switch mode {
        case 2u: { way = vec2f(.225 * velocity * age * (2. * q.z - 1.), 0.); }
        case 3u: {
            way = vec2f(.027 * turbulence * sin(4.1 * age + TAU * r.x), -.2 * velocity * age) * select(.4, 1., le);
            falls = -.1;
        }
        case 4u: { way = velocity * age * (vec2f(.07, .03) * disc - vec2f(0., .055)); falls = -falls; }
        case 5u: { return rot(way, (1.9 * gravity * age - 3.1 * turbulence) * age); }
        case 6u: { way.y -= .48 * turbulence * velocity * age; }
        case 7u: {
            let drag = max(.0001, .6 * abs(turbulence));
            way *= 1.85 * (1. - exp(-drag * age)) / (drag * max(age, .0001));
        }
        case 10u: {
            // Farther one way than another, the more so the more Turbulence.
            let place = q.x * 7.;
            let low = floor(place);
            let lobes = mix(random(u32(low) + 77u), random((u32(low) + 1u) % 7u + 77u), smoothstep(0., 1., place - low));
            way *= pow(1.2 * lobes + .25, min(abs(turbulence), 6.));
        }
        case 11u: {
            let wide = .45 * sign(gravity) * pow(abs(gravity), .55) * age * age;
            return vec2f(wide * cos(theta + 2.4 * turbulence * age), select(-.21, -.18, le) * velocity * sqrt(age));
        }
        case 12u, 13u: { way *= .63 * turbulence; }
        case 8u: { if !le { way *= .3; falls = .47; } }
        case 15u: { way = vec2f(0.); }
        case 23u: { return vec2f(0.); }
        case 16u, 17u: { falls = select(-.3, -.14, le); }
        case 18u: { falls = -.24; }
        case 19u: { falls = .22; }
        case 20u: { way *= 2.6; falls = .42; }
        case 21u: { way *= .9; falls = -.08; }
        case 24u: { way = vec2f(0.); falls = -.2; }
        case 22u: {
            return vec2f((.15 + .25 * r.x) * gravity, -.12 * r.y * turbulence) * age * vec2f(1., age);
        }
        default: {}
    }
    return way + vec2f(0., falls * gravity * age * age);
}

fn classic_particle(birth: Birth, age: f32) -> Sprite {
    let le = cfg.kind == CLASSIC_LE;
    let base = select(0u, 3u, le);
    var mode = u32(f(base + 9u));
    if !le { mode = CLASSIC_MODES[clamp(mode, 1u, 18u) - 1u]; }
    if mode == 0u || mode == 14u { return Sprite(); }
    let whole = length(cfg.size);
    let r = noise3(hash(birth.id) + 8u);
    var origin = r.xy * cfg.size;
    if le {
        let around = TAU * r.x;
        origin = emitter_at(birth.time, pt(3)) + vec2f(cos(around), sin(around)) * sqrt(r.y) * vec2f(f(1), f(2)) * .005 * whole;
    }
    let a = clamp(age / max(.00001, birth.life), 0., 1.);
    let at = origin + classic_way(mode, birth.id, age, base) * whole + .5;
    var opacity = f(base + 6u) * .01 * (1. - a);
    if mode == 9u { opacity *= random(hash(birth.id) + u32(frame.timing.x / cfg.moment + .5)); }
    var color = mix(rgb(base + 7u), rgb(base + 8u), a);
    if mode == 8u || mode == 23u { color = straight(source_at(clamp(select(origin, emitter_at(birth.time, pt(3)), le), vec2f(0.), cfg.size - 1.))).rgb; }
    if mode == 15u && le { opacity *= (1. - a) * .5; }
    if mode == 21u { opacity *= .72; }
    // (Those that show the layer are as opaque as they can be.)
    if mode == 8u && le { opacity = 1. - a; }
    if mode == 23u { opacity = min(1., 1.5 * (1. - a)); }
    if mode == 24u { opacity = f(base + 6u) * .01 * min(1., 3. * (1. - a)); }
    let look = vec4f(color, opacity);
    if mode <= 13u {
        let back = origin + classic_way(mode, birth.id, max(0., age - cfg.moment), base) * whole + .5 - at;
        let long = length(back);
        return sprite(at + .5 * back, vec2f(.5 * max(long, .84) + 1., 1.5), atan2(back.y, select(back.x, .001, abs(back.x) < .001)), SHAPE_LINE, look);
    }
    // The others are larger the older they are, and with Turbulence.
    var size = a * (.09 + .035 * r.z) * select(.5, 1., le);
    var kind = 5.;
    switch mode {
        case 15u: { kind = 2.; size = .004 + .021 * a; }
        case 16u: { kind = 4.; }
        case 17u: { size *= select(1.5, 1.1, le); }
        case 18u: { kind = 7.; }
        case 19u: { kind = 6.; }
        case 20u: { kind = 5.; size = (.002 + .024 * a) * select(.88, .51, le); }
        case 21u: { size = .065 + .025 * a; }
        case 22u: { size = .003 + .025 * a; }
        // (It is as large as it gets before a quarter of its life is over.)
        case 23u: { kind = 8.; size = .056 * min(1., 4. * a); }
        case 24u: { kind = 17.; size *= 1.5; }
        default: {}
    }
    // Star Light's stars and the Rain Drops grow with Velocity instead.
    size *= abs(f(base + select(5u, 1u, mode == 15u || mode == 23u))) * whole;
    if size <= 0. { return Sprite(); }
    if mode == 20u {
        // A drop: its tail is where it was 75 milliseconds ago.
        let back = origin + classic_way(mode, birth.id, max(0., age - .075), base) * whole + .5 - at;
        let long = length(back);
        return sprite(at + .5 * back, vec2f(.5 * long + size + 1., size + 1.), atan2(back.y, select(back.x, .001, abs(back.x) < .001)), SHAPE_TEAR, look);
    }
    var result = sprite(at, vec2f(size * select(1., 2., kind == 2.) + 1.), 0., 20. + kind, look);
    if kind >= 17. { result.y = vec4f(result.y.xy, at); }
    return result;
}
