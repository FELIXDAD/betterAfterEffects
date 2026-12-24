// CC Particle World (AE 26.2.1): as CC Particle Systems II, in space. Places are measured
// by the layer's width, speeds by its diagonal.
const SHAPE_BAR = 47.;

// `vel` is how fast it was thrown, `falls` what gravity adds; `way` is where it was thrown.
struct State {
    pos: vec3f, birth: f32, vel: vec3f, variation: f32, falls: vec3f, touched_floor: bool, way: vec3f
}

fn about(v: vec3f, axis: vec3f, angle: f32) -> vec3f {
    let c = cos(angle);
    return v * c + cross(axis, v) * sin(angle) + axis * dot(axis, v) * (1. - c);
}
// Any way at all, as likely as any other.
fn any_way(q: vec2f) -> vec3f {
    let up = 1. - 2. * q.x;
    let round = sqrt(max(0., 1. - up * up));
    return vec3f(round * cos(TAU * q.y), up, round * sin(TAU * q.y));
}

// A random number at every whole place, and between them what is between.
fn lump(p: vec3f, seed: u32) -> f32 {
    let low = floor(p);
    let k = smoothstep(vec3f(0.), vec3f(1.), p - low);
    var sum = 0.;
    for (var i = 0u; i < 8u; i++) {
        let corner = vec3f(vec3u(i, i >> 1u, i >> 2u) & vec3u(1u));
        let at = vec3u(vec3i(low + corner) + 4096);
        let much = mix(1. - k, k, corner);
        sum += much.x * much.y * much.z * random(hash(at.x + 8192u * at.y) + hash(at.z + seed));
    }
    return sum;
}
fn lumps(way: vec3f, extra: f32) -> f32 {
    let p = way * extra * 3.6 + .5;
    let n = .65 * lump(p, 0u) + .35 * lump(p * 2.1, 1u);
    return mix(.17, .08 + .72 * pow(smoothstep(.15, .85, n), 1.7), smoothstep(0., .2, abs(extra)));
}

// Where it is born, and how fast it goes.
fn world_spawn(id: u32, birth: f32) -> State {
    let key = hash(id);
    let q = noise3(key);
    let r = noise3(key + 3u);
    var s = State(vec3f(0.), birth, vec3f(0.), random(key + 6u), vec3f(0.), false, vec3f(0.));
    let width = cfg.size.x;
    var center = vec3f(cfg.size * .5, 0.) + vec3f(f(7), f(8), f(9)) * width;
    var inherited = vec3f(0.);
    if cfg.history.x > 1u {
        var lo = 0u;
        var hi = cfg.history.x - 1u;
        while hi > lo + 1u {
            let mid = (lo + hi) / 2u;
            if cfg.trajectory[mid].w <= birth { lo = mid; } else { hi = mid; }
        }
        let a = cfg.trajectory[lo];
        let b = cfg.trajectory[hi];
        let dt = max(.000001, b.w - a.w);
        center = mix(a.xyz, b.xyz, clamp((birth - a.w) / dt, 0., 1.));
        inherited = (b.xyz - a.xyz) / dt * f(17) * .01;
    }
    let extra = f(19);
    var axis = vec3f(f(95), f(96), f(97));
    axis = select(vec3f(0., -1., 0.), axis / max(length(axis), .0001), length(axis) > .0001);
    // Across the axis, turned about it by Extra Angle.
    let flat_ = vec3f(axis.z, 0., -axis.x);
    let across = select(vec3f(1., 0., 0.), flat_ / max(length(flat_), .0001), length(flat_) > .001);
    let ball = any_way(q.xy);
    // Those that go any way are born that way from the middle, too.
    let q2 = noise3(key + 9u);
    let anim = u32(f(15));
    let from_ = select(any_way(q2.xy), ball, anim == 1u || anim == 5u || anim == 6u || anim == 9u || anim == 13u);
    s.pos = center + from_ * pow(q2.z, 1. / 3.) * vec3f(f(10), f(11), f(12)) * width;
    let ring = about(across, axis, TAU * q.x);
    // Nearly as fast as any other: few are slow.
    let burst = ball * .53 * pow(q.z, .22);
    var v = burst;
    switch anim {
        case 2u: { v = 1.04 * about(across, axis, -radians(f(20) + 90. * extra * (2. * q.x - 1.))); }
        case 3u: {
            let lean = radians(90.) * extra * q.z;
            v = .52 * (axis * cos(lean) + ring * sin(lean));
        }
        case 7u: { v = ring * .52 * sqrt(q.z); }
        case 8u: { v = axis * 1.565 + ring * .505; }
        case 9u: { v = burst * .2; }
        case 11u: { v = ring * .523; }
        // How fast it goes hangs on which way: a lumpy ball, or half of one going up.
        case 13u: { v = ball * lumps(ball, extra); }
        case 14u: {
            let half_ = ball * .6 * lumps(ball, extra);
            v = axis * (.53 + abs(dot(half_, axis))) + half_ - axis * dot(half_, axis);
        }
        default: {}
    }
    s.way = v / max(length(v), .000001);
    v *= f(16);
    // (Jet Sideways is thrown about by Extra alone.)
    if anim == 11u { v += any_way(r.xy) * pow(r.z, 1. / 3.) * .15 * extra; }
    s.vel = v * length(cfg.size) + inherited;
    return s;
}

// `from_` is how old it is, `dt` how much later it is asked for.
fn integrate(s: State, from_: f32, dt: f32) -> State {
    // Fire goes up. Resistance slows what falls as well, Viscous only what is thrown.
    let g = vec3f(f(100), f(101), f(102)) * f(18) * 1.3 * length(cfg.size) * select(1., -1., u32(f(15)) == 9u);
    let slows = select(0., .98 * pow(max(f(41), .0001), .82), f(41) > .001);
    let drag = slows + select(0., 1.5, u32(f(15)) == 5u);
    var next = s;
    if drag > .001 {
        let decay = exp(-drag * dt);
        next.pos += s.vel * (1. - decay) / drag;
        next.vel = s.vel * decay;
    } else {
        next.pos += s.vel * dt;
    }
    if slows > .001 {
        // From rest it comes to g * age * (1 - exp(-slows * age)) / slows.
        let decay = exp(-slows * dt);
        let gone = (1. - decay) / slows;
        let early = exp(-slows * from_);
        next.pos += s.falls * gone + g * ((dt - gone) / slows + early * (gone / slows - dt * decay / slows));
        next.falls = s.falls * decay + g * (gone + early * dt * decay);
    } else {
        next.pos += s.falls * dt + g * dt * dt;
        next.falls = s.falls + 2. * g * dt;
    }
    return next;
}

fn at_age(id: u32, birth: f32, age: f32, life: f32) -> State {
    var s = world_spawn(id,birth);
    let action = u32(f(66));
    if action < 2u { return integrate(s, 0., age); }
    let floor_y = cfg.size.y * .5 + f(3)*cfg.size.x;
    let bounce = clamp((f(67)+(s.variation-.5)*f(68))*.01,0.,2.);
    let scatter = (s.variation-.5)*f(69)*.01;
    // A birth-anchored grid keeps seeks deterministic at every lifespan.
    let step_size = max(1./60., life/1024.);
    let steps = min(1024u, u32(ceil(age/step_size)));
    for (var step = 0u; step < steps; step++) {
        let elapsed = f32(step)*step_size;
        let dt = clamp(age-elapsed, 0., step_size);
        var next = integrate(s, elapsed, dt);
        if next.pos.y >= floor_y && next.vel.y + next.falls.y >= 0. {
            let hit = dt * clamp((floor_y-s.pos.y)/max(1e-6,next.pos.y-s.pos.y),0.,1.);
            var contact = integrate(s, elapsed, hit);
            contact.pos.y = floor_y;
            contact.touched_floor = true;
            if action == 3u { contact.vel = vec3f(0.); contact.falls = vec3f(0.); return contact; }
            let impact = max(0., contact.vel.y + contact.falls.y);
            contact.falls.y = 0.;
            contact.vel.y = select(0.,-impact*bounce,action == 4u);
            contact.vel.x += select(0.,impact*scatter,action == 4u);
            next = integrate(contact, elapsed + hit, dt - hit);
            if next.pos.y >= floor_y {
                next.pos.y = floor_y;
                next.vel.y = min(0., next.vel.y);
                next.falls.y = 0.;
            }
        }
        s = next;
    }
    return s;
}

// Twirl and Vortex go round the axis as they go, less and less; Twirly at one speed, and
// from a circle of its own.
fn world_turned(id: u32, p: vec3f, age: f32) -> vec3f {
    let anim = u32(f(15));
    let extra = f(19);
    if anim < 6u || anim > 8u { return p; }
    var axis = vec3f(f(95), f(96), f(97));
    axis = select(vec3f(0., -1., 0.), axis / max(length(axis), .0001), length(axis) > .0001);
    let center = vec3f(cfg.size * .5, 0.) + vec3f(f(7), f(8), f(9)) * cfg.size.x;
    if anim == 7u {
        let q = noise3(hash(id));
        let flat_ = vec3f(axis.z, 0., -axis.x);
        let across = select(vec3f(1., 0., 0.), flat_ / max(length(flat_), .0001), length(flat_) > .001);
        let ring = about(across, axis, TAU * q.x) * .52 * sqrt(q.z);
        return center + about(p - center + ring * .82 * extra * length(cfg.size), axis, 3.285 * age);
    }
    // (With Extra below nothing it goes faster and faster instead, until it is past counting.)
    let slowed = 1. + 3.7 * extra * age;
    let turn = select(23.6, 13.5, anim == 6u) * age / select(slowed, .01, abs(slowed) < .01);
    return center + about(p - center, axis, turn);
}

// As far as it went in a frame, `back` on the picture, and as wide as its size: a flat
// piece that lies level, whichever way it goes.
fn ribbon(at: vec2f, back: vec2f, middle: vec3f, way: vec3f, wide: f32, angle: f32, kind: f32, color: vec4f) -> Sprite {
    let level = vec3f(way.z, 0., -way.x);
    let side = level / max(length(level), .000001) * .5 * wide;
    let one = frame.projection * vec4f(middle + side, 1.);
    let other = frame.projection * vec4f(middle - side, 1.);
    let across = one.xy / max(.001, one.w) - other.xy / max(.001, other.w);
    let along = back / max(length(back), .001);
    let area = abs(back.x * across.y - back.y * across.x);
    let thick = area / max(length(back), .001);
    if thick < 1. {
        // Seen from its edge it is a line.
        let long = length(back) + abs(dot(across, along));
        return sprite(at, vec2f(.5 * long + 1.6, 1.5), angle, SHAPE_LINE, color);
    }
    let slant = area / (length(back) * length(across));
    let half_ = along * (.5 * length(back) + 1. / slant);
    let other_half = across * (.5 + 1. / (slant * length(across)));
    return Sprite(vec4f(at, half_), vec4f(other_half, 0., 0.), vec4f(0., 0., kind, 0.), color);
}

fn opacity_map(i: u32) -> f32 {
    return cfg.opacity[i / 4u][i % 4u];
}

// How much of a texture as large as `whole` is shown, of each side; `square`: as much of both.
fn piece_of(whole: vec2f, square: bool) -> vec2f {
    let side = (1. - clamp(f(46) * .01, 0., .999)) * max(whole.x, whole.y);
    return min(whole, vec2f(min(side, select(1e9, min(whole.x, whole.y), square)))) / whole;
}

// Whether `world_particle` is nearer than `frame.focal`.
var<private> in_front: bool;

fn world_particle(id: u32, t: f32, s: State, lifespan: f32) -> Sprite {
    let age = t - s.birth;
    let a = clamp(age / max(.000001, lifespan), 0., 1.);
    let q = noise3(hash(id) + 12u);
    let whole = length(cfg.size);
    var pos = world_turned(id, s.pos, age);
    var before = world_turned(id, s.pos - (s.vel + s.falls) * cfg.moment, max(0., age - cfg.moment));
    if u32(f(15)) == 9u {
        // Fire swings, a little above where it is born, each particle as wide as it is.
        let k = noise3(hash(id) + 15u);
        let wide = f(19) * whole * vec3f(.0725 * sin(TAU * k.x), -.0437, .0725 * sin(TAU * random(hash(id) + 20u)));
        let half_ = radians(90.);
        pos += wide * sin(vec3f(11. * age + TAU * k.y, half_, 11. * age + TAU * k.z));
        let ago = 11. * max(0., age - cfg.moment);
        before += wide * sin(vec3f(ago + TAU * k.y, half_, ago + TAU * k.z));
    }
    var there = s.birth >= 0. && age < lifespan;
    let floor_y = cfg.size.y * .5 + f(3) * cfg.size.x;
    let below = pos.y > floor_y;
    if f(64) == 2. { there = there && !below; }
    if f(64) == 3. { there = there && (below || s.touched_floor); }
    if f(65) == 2. {
        pos.y = 2. * floor_y - pos.y;
        before.y = 2. * floor_y - before.y;
    }
    if f(65) == 3. {
        // Along the light.
        let light = vec3f(f(87), f(88), f(89));
        let slant = light / select(light.y, .01, abs(light.y) < .01);
        pos += slant * (floor_y - pos.y);
        before += slant * (floor_y - before.y);
    }
    let point = frame.projection * vec4f(pos, 1.);
    let along = max(.001, point.w);
    // (One just there is not.)
    in_front = point.w < frame.focal * .999999;
    // (AE counts places from the middle of the first pixel.)
    let seen = point.xy / along + .5;
    there = there && point.w > select(.001, 1., point.z > 0.);
    let aside = point + frame.projection[0];
    let near = clamp(select(distance(point.xy / along, aside.xy / max(.001, aside.w)), point.z / along, point.z > 0.), .001, 100.);
    let in_space = max(0., mix(f(24), f(25), a) * (1. + f(26) * .01 * (2. * s.variation - 1.))) * whole / 30.;
    let size = in_space * near;
    let at = a * 256.;
    var opacity = f(27) * .01 * mix(opacity_map(u32(at)), opacity_map(min(u32(at) + 1u, 256u)), fract(at));
    let src = straight(source_at(clamp(cfg.size * .5 + vec2f(f(7), f(8)) * cfg.size.x, vec2f(0.), cfg.size - 1.)));
    let map = u32(f(28));
    var from_ = select(rgb(29), src.rgb, map == 3u || map == 5u);
    var to = select(rgb(30), src.rgb, map >= 4u);
    if map == 1u {
        let phase = min(a * 4., 3.99999);
        let k = 74u + u32(phase);
        from_ = mix(rgb(k), rgb(k + 1u), fract(phase));
        to = from_;
    }
    var c = mix(from_, to, a) * (1. - f(40) * .01 * max(0., -dot(s.way, sun())));
    if f(82) > 1. {
        // By how far it is from the eye.
        let fog = smoothstep(0., max(.001, f(83)) * cfg.size.x, point.w);
        if f(82) == 3. { c = mix(c, rgb(84), fog); } else { opacity *= 1. - fog; }
    }
    let color = vec4f(c, select(0., opacity, there));
    let kind = u32(f(23));
    let back = (frame.projection * vec4f(before, 1.)).xy / max(.001, (frame.projection * vec4f(before, 1.)).w) + .5 - seen;
    let long = length(back);
    let direction = atan2(back.y, select(back.x, .001, abs(back.x) < .001));
    if kind == 1u { return sprite(seen + .5 * back, vec2f(.5 * long + 1.6, 1.5), direction, SHAPE_LINE, color); }
    if kind == 9u || kind == 10u {
        return ribbon(seen + .5 * back, back, .5 * (pos + before), pos - before, in_space, direction,
            select(SHAPE_WEDGE, SHAPE_BAR, kind == 10u), color);
    }
    // The shapes as CC Particle Systems II numbers them.
    let shapes = array<u32, 27>(0u, 0u, 2u, 0u, 4u, 5u, 6u, 7u, 0u, 0u, 0u, 10u, 11u, 14u, 15u, 13u, 12u, 0u,
        17u, 18u, 19u, 20u, 21u, 0u, 0u, 0u, 0u);
    let shape_ = shapes[min(kind, 26u)];
    // The texture's frame, for those that have one.
    var texture = 2.;
    if f(47) == 1. {
        for (var i = 1u; i < 4u; i++) {
            if s.birth >= frame.maps[i].x { texture = 2. + f32(i); }
        }
    } else if f(47) == 3. {
        texture += round(clamp(age / max(.001, frame.maps[3].x), 0., 1.) * 3.);
    }
    let textured = kind == 13u || kind == 14u || kind >= 24u;
    if textured && f(45) <= 0. { return Sprite(); }
    let spin = radians(f(42) * (q - .5) + f(43) * age * (noise3(hash(id) + 18u) - .5) * 2.);
    if kind >= 24u {
        // The texture, always upright and in its own shape; or a disc of it, or one that
        // fades. The more Scatter, the smaller a piece of it, from anywhere.
        let whole_ = max(vec2f(1.), frame.maps[u32(texture) - 2u].zw);
        let piece = piece_of(whole_, kind != 24u);
        var turn = spin.z;
        if f(49) > 0. { turn = direction + radians(90.); }
        var half_ = vec2f(size);
        if kind == 24u {
            turn = 0.;
            half_ *= piece * whole_ / max(piece.x * whole_.x, piece.y * whole_.y);
        }
        let style = select(select(TILE, DISC, kind == 25u), SOFT, kind == 26u);
        var result = sprite(seen, half_, turn, style, color);
        result.y = vec4f(result.y.xy, .5 + (q.xy - .5) * (1. - piece));
        result.brush = vec4f(.5 * piece, style, texture);
        return result;
    }
    let solid = shape_ >= 10u && shape_ <= 15u;
    let reach = size * select(select(1., 1.75, solid), 2., shape_ == 2u) + 1.;
    var result = sprite(seen, vec2f(reach), 0., 20. + f32(shape_), color);
    if solid {
        var angles = spin;
        switch u32(f(71)) {
            case 1u: { angles = vec3f(spin.x, 0., 0.); }
            case 2u: { angles = vec3f(0., spin.y, 0.); }
            case 3u: { angles = vec3f(0., 0., spin.z); }
            default: {}
        }
        // (Which frame of the texture goes with the shape, and which piece of it.)
        let place = dot(floor(q.xy * 32.), vec2f(128., 4096.));
        let which = select(0., 40. + 10. * (texture - 2.) + place, textured);
        result.y = vec4f(result.y.xy, angles.xy);
        result.brush = vec4f(0., 0., result.brush.z + which, angles.z);
    } else if shape_ >= 17u {
        result.y = vec4f(result.y.xy, seen);
    }
    return result;
}
