// CC Particle World draws the particles that are farther than `frame.focal` first, the
// newest last; and over them those nearer, the oldest last (AE 26.2.1). They are not sorted.
// The nearer ones have the sign of their opacity turned until `arrange` has put them there.
fn put(at: u32, sprite: Sprite) {
    sprites[at] = sprite;
    if frame.order == BOTH_SIDES {
        if in_front { sprites[at].color.a = -sprite.color.a; }
    } else if in_front != (frame.order == IN_FRONT) {
        sprites[at] = Sprite();
    }
}

@group(0) @binding(2) var<storage, read_write> arranged: array<Sprite>;
@group(0) @binding(16) var<storage, read_write> tallies: array<u32>;
const TALLIED = 128u;

// How many of each 128 particles are in front.
@compute @workgroup_size(128)
fn tally(@builtin(global_invocation_id) id: vec3u) {
    let first = id.x * TALLIED;
    if first >= frame.count { return; }
    var n = 0u;
    for (var i = first; i < min(first + TALLIED, frame.count); i++) { n += u32(sprites[i].color.a < 0.); }
    tallies[id.x] = n;
}

@compute @workgroup_size(128)
fn arrange(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= frame.count { return; }
    // Of those in front, how many come before it.
    var n = 0u;
    let block = id.x / TALLIED;
    for (var i = 0u; i < block; i++) { n += tallies[i]; }
    for (var i = block * TALLIED; i < id.x; i++) { n += u32(sprites[i].color.a < 0.); }
    var sprite = sprites[id.x];
    let place = select(id.x - n, frame.count - 1u - n, sprite.color.a < 0.);
    sprite.color.a = abs(sprite.color.a);
    arranged[place] = sprite;
}

@compute @workgroup_size(128)
fn advance_emitter(@builtin(global_invocation_id) tid: vec3u) {
    if tid.x >= frame.count {
        return;
    }
    let last = frame.count - 1u;
    let slot = select(tid.x, last - tid.x, frame.order == OLD_LAST || frame.order == IN_FRONT);
    let particle_birth = birth_at(slot);
    let id = particle_birth.id;
    let birth = particle_birth.time;
    let life = particle_birth.life;
    let age = max(0.,frame.timing.x-birth);
    if age >= life {
        put(tid.x, Sprite());
        return;
    }
    if cfg.kind == CLASSIC || cfg.kind == CLASSIC_LE {
        sprites[tid.x] = classic_particle(particle_birth, age);
        return;
    }
    if cfg.kind == SYSTEMS {
        sprites[tid.x] = system_particle(particle_birth, age);
        return;
    }
    let held = f(91) * .01 * life;
    put(tid.x, world_particle(id, frame.timing.x, at_age(id, birth, max(0., age - held), life), life));
}

@compute @workgroup_size(128)
fn advance_weather(@builtin(global_invocation_id) tid: vec3u) {
    if tid.x >= frame.count {
        return;
    }
    let id = frame.first_interval.first_id + tid.x;
    if cfg.kind == BUBBLES {
        sprites[tid.x] = bubble(id, frame.timing.x);
    } else {
        sprites[tid.x] = falling(id, frame.timing.x);
    }
}

@compute @workgroup_size(128)
fn advance_drizzle(@builtin(global_invocation_id) tid: vec3u) {
    if tid.x >= frame.count {
        return;
    }
    let order=select(tid.x,frame.count-1u-tid.x,cfg.kind==FOAM && f(50)==2.);
    let birth=birth_at(order);
    if cfg.kind==FOAM {sprites[tid.x]=foam(birth,frame.timing.x);return;}
    let at = noise3(hash(birth.id)).xy * cfg.size;
    let age = (frame.timing.x-birth.time) / max(.000001,birth.life);
    let there = age > 0. && age < 1.;
    // Its ring grows evenly, whatever the layer's size.
    let r = 1.19 * age * f(6);
    sprites[tid.x] = sprite(at, vec2f(r), 0., 11., vec4f(age * (1.-age), f(3) / 360., r, select(0., 1., there)));
}

@compute @workgroup_size(128)
fn advance_tiles(@builtin(global_invocation_id) tid: vec3u) {
    if tid.x >= frame.count {
        return;
    }
    sprites[tid.x] = tiles(frame.first_interval.first_id + tid.x, frame.timing.x);
}

struct Vary {
    @builtin(position) pos: vec4f, @location(0) local: vec2f, @location(1) uv: vec2f,
    @location(2) @interpolate(flat) brush: vec2f, @location(3) @interpolate(flat) color: vec4f,
    @location(4) @interpolate(flat) origin: vec2f,
}

@vertex
fn vertex(@builtin(vertex_index) id: u32, @location(0) x: vec4f, @location(1) y: vec4f, @location(2) brush: vec4f, @location(3) color: vec4f) -> Vary {
    let q = vec2f(f32(id&1u), f32(id>>1u)) * 2.-1.;
    let xy = x.xy + x.zw * q.x + y.xy * q.y;
    let ndc = (xy-frame.viewport.xy) / frame.viewport.zw * 2.-1.;
    return Vary(vec4f(ndc.x, -ndc.y, 0., 1.), q, y.zw + brush.xy * q, brush.zw, color,y.zw);
}

@fragment
fn fragment(v: Vary) -> @location(0) vec4f {
    var c = v.color;
    var alpha = c.a;
    let kind = u32(v.brush.x);
    if kind == u32(SHAPE_LINE) || kind == u32(SHAPE_BAR) || kind == u32(SHAPE_WEDGE) { return streak(v, kind); }
    if kind == u32(SHAPE_DROP) || kind == u32(SHAPE_CLEAR_DROP) { return drop_(v, kind); }
    if kind == u32(SHAPE_TEAR) { return tear(v); }
    if kind > u32(SHAPE_LINE) { return shape(v, kind); }
    let r = length(v.local);
    if alpha <= 0. {
        discard;
    }
    if kind == u32(MERCURY_FIELD) {
        // (Red is nothing for CC Glue Gun, whose blobs are fuller.)
        let weight = max(0., 1. - r * r);
        return vec4f(weight * weight * mix(1., weight, c.r) * alpha);
    }
    let aa = clamp(dot(abs(v.local) / max(.001, r), fwidth(v.local)), .02, .65);
    if kind == u32(TRIANGLE) && v.local.x + v.local.y>0. {
        discard;
    }
    let irregular_piece=cfg.kind==SHATTER && irregular(u32(f(6)));
    if irregular_piece {
        if any(v.uv<vec2f(0.))||any(v.uv>=vec2f(1.)){discard;}
        let edge=fracture_distance(v.uv,v.origin);
        if edge<0.{discard;}
        if kind==u32(WIRE){alpha*=1.-smoothstep(.025,.11,edge);}
    }
    if kind == u32(WIRE) && !irregular_piece {
        alpha *= smoothstep(.83, 1., max(abs(v.local.x), abs(v.local.y)));
    }
    if kind != u32(TILE) && kind != u32(TRIANGLE) && kind != u32(WIRE) {
        var radius = 1.;
        if kind == u32(STAR) {
            radius = .5 + .5 * cos(5.*atan2(v.local.y, v.local.x));
        }
        alpha *= 1.-smoothstep(radius-aa * .5, radius + aa * .5, r);
        if kind == u32(SOFT) {
            alpha *= max(0., 1.-r * r);
        }
        if kind == u32(SPHERE) || kind == u32(BUBBLE) {
            let n = vec3f(v.local, sqrt(max(0., 1.-r * r)));
            var light = normalize(vec3f(-.45, -.65, 1.));
            if cfg.kind == WORLD {
                light = normalize(vec3f(f(87), -f(88), f(89)) + .00001);
            }
            let spec = pow(max(0., dot(n, light)), 20.);
            if kind == u32(BUBBLE) {
                let rim = pow(min(r, 1.), 4.);
                var shade = .14 + .86 * rim;
                alpha *= clamp(shade + spec, 0., 1.);
                c = vec4f(c.rgb * (.6 + .4 * rim) + spec, c.a);
            } else {
                c = vec4f(c.rgb * (.3 + .7 * max(0., dot(n, light))) + spec * .28, c.a);
            }
        }
        if kind == 11u {
            // The slope of a height that runs out with the ring, a wave every 31 pixels,
            // and is nothing in the middle and at the ring (AE 26.2.1).
            if r >= 1. { discard; }
            let size = v.color.z;
            let every = TAU / 31.1 * v.color.y;
            let phase = every * size * (1.-r) + 1.75;
            let over = 5.38 * r * sqrt(r) * (1.-r);
            let steep = 5.38 * sqrt(r) * (1.5-2.5 * r) / max(size, 1.);
            let slope = 8.28 * v.color.x * (steep * cos(phase) + over * every * sin(phase));
            return vec4f(v.local / max(.001, r) * slope, 0., 1.);
        }
    }
    if alpha <= 0. {
        discard;
    }
    let uv = v.uv;
    var sample_color = vec4f(1.);
    switch u32(v.brush.y) {
        case 1u: {
            sample_color = straight(source_at(uv * cfg.size));
        }
        case 2u: {
            sample_color = straight(map_at(map0, 0u, uv));
        }
        case 3u: {sample_color = straight(map_at(map1,1u,uv));}
        case 4u: {
            sample_color = straight(map_at(map2, 2u, uv));
        }
        case 5u: {
            sample_color = straight(map_at(map3, 3u, uv));
        }
        case 6u: {sample_color=straight(textureLoad(side_map,vec2i(clamp(uv,vec2f(0.),vec2f(.999999))*frame.side_size.xy),0));}
        default: {}
    }
    alpha = clamp(alpha * sample_color.a, 0., 1.);
    var rgb = c.rgb * sample_color.rgb;
    if cfg.limited != 0u { rgb = saturate(rgb); }
    return vec4f(rgb * alpha, alpha);
}

@compute @workgroup_size(128)
fn advance_mercury(@builtin(global_invocation_id) tid:vec3u) {
    if tid.x < frame.count { sprites[tid.x] = mercury(birth_at(tid.x), frame.timing.x); }
}


@compute @workgroup_size(128)
fn advance_playground(@builtin(global_invocation_id) tid:vec3u) {
    if tid.x < frame.count { sprites[tid.x] = playground(birth_at(tid.x), frame.timing.x); }
}
