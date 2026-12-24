// The layer at a place, in the middle of four pixels; past its edge it is turned back.
fn sampled(place: vec2f) -> vec4f {
    let far = 2. * cfg.size;
    let in_two = place - far * floor(place / far);
    let q = min(in_two, far - in_two) - .5;
    let part = q - floor(q);
    let low = max(floor(q), vec2f(0.)) + .5;
    let high = min(floor(q) + 1.5, cfg.size - .5);
    let above = mix(source_at(low), source_at(vec2f(high.x, low.y)), part.x);
    let below = mix(source_at(vec2f(low.x, high.y)), source_at(high), part.x);
    return mix(above, below, part.y);
}
// Where CC Particle World's light comes from, the eye looking along z and down along y.
fn sun() -> vec3f {
    return -normalize(vec3f(f(87), f(88), f(89)) + .000001);
}
// Lighter on the sides it shines on, and darker on the others.
fn lit(color: vec3f, to_light: f32) -> vec3f {
    let light = 1. + .375 * to_light;
    return mix(color * min(light, 1.), vec3f(1.), max(0., light - 1.));
}
// What the camera sees as `v` (right, down and away) in the space it looks at.
fn in_world(v: vec3f) -> vec3f {
    let x = vec3f(frame.projection[0].x, frame.projection[1].x, frame.projection[2].x);
    let y = vec3f(frame.projection[0].y, frame.projection[1].y, frame.projection[2].y);
    let w = vec3f(frame.projection[0].w, frame.projection[1].w, frame.projection[2].w);
    let away = normalize(select(cross(x, y), w, dot(w, w) > 1e-12));
    let right = normalize(x - away * dot(x, away));
    return right * v.x + cross(away, right) * v.y + away * v.z;
}
fn unturned(p: vec3f, a: vec3f) -> vec3f {
    // Back about z, then y, then x.
    let q = vec3f(rot(p.xy, -a.z), p.z);
    let r = vec3f(rot(vec2f(q.x, q.z), a.y), q.y);
    let s = vec3f(r.x, r.z, r.y);
    return vec3f(s.x, rot(s.yz, -a.x));
}
// Where a line from the eye goes into a solid: how far along, and that side's normal.
fn cube_hit(o: vec3f, way: vec3f) -> vec4f {
    // (Along a side it goes past it, not nowhere.)
    let d = select(way, vec3f(.000001), abs(way) < vec3f(.000001));
    let t = (-sign(d) - o) / d;
    let near = max(t.x, max(t.y, t.z));
    let hit = abs(o + near * d);
    if max(hit.x, max(hit.y, hit.z)) > 1.0001 { return vec4f(0.); }
    return vec4f(-sign(d) * vec3f(t >= vec3f(near)), 1.);
}
// (No regular one: its corners are a square's, two of them in front and two behind.)
fn tetra_hit(o: vec3f, d: vec3f) -> vec4f {
    let sides = array<vec3f, 4>(vec3f(0., 2., -1.), vec3f(0., -2., -1.), vec3f(2., 0., 1.), vec3f(-2., 0., 1.));
    var near = -1000.;
    var far = 1000.;
    var normal = vec3f(0.);
    for (var i = 0; i < 4; i++) {
        let n = sides[i] * .4472136;
        let along = dot(d, n);
        let t = (.4472136 - dot(o, n)) / select(along, .000001, abs(along) < .000001);
        if along < 0. {
            if t > near { near = t; normal = n; }
        } else {
            far = min(far, t);
        }
    }
    return select(vec4f(0.), vec4f(normal, 1.), near <= far);
}
// The shapes of CC Particle Systems II, of CC Particle World and CC Bubbles.
fn shape(v: Vary, which: u32) -> vec4f {
    let c = v.color;
    // From 74 on with a frame of the texture, ten for each; and past 128, which piece of it.
    let tiled = which % 128u;
    let textured = tiled >= 74u;
    let kind = select(tiled, 34u + (tiled - 74u) % 10u, textured);
    let size = max(1. / length(fwidth(v.local)) * 1.41421356, .001);
    // In radii; the sprite goes a pixel, or more, past the radius.
    let past = select(select(1., 1.75, kind >= 30u && kind <= 35u), 2., kind == 22u);
    let radius = max((size - 1.) / past, .001);
    let p = v.local * size / radius;
    let r = length(p);
    // (Its edge lies a third of a pixel inside its radius.)
    let rim = saturate((1. - r) * radius + .1);
    // Of a solid: where the eye's line goes, seen from it as if it were not turned; and of
    // a flat one, how far inside its edges that is. (Before any branch: how fast it changes
    // is asked of the pixels beside it.)
    let a = vec3f(v.origin, v.brush.y);
    var o = vec3f(p, 0.);
    var d = vec3f(0., 0., 1.);
    if cfg.kind == WORLD {
        o = in_world(o);
        d = in_world(d);
    }
    o = unturned(o, a);
    d = unturned(d, a);
    let on = o.xy - d.xy * o.z / select(d.z, .02, abs(d.z) < .02);
    let inside = select(min(1. - abs(on.x), 1. - abs(on.y)), min(.5 * (1. + on.y) - abs(on.x), 1. - on.y),
        kind == 30u || kind == 34u);
    let slope = max(fwidth(inside), .000001);
    var alpha = 1.;
    var rgb_ = c.rgb;
    switch kind {
        case 22u: {
            let far = pow(saturate(1. - .5 * abs(p)), vec2f(1.5)) * saturate(1. - abs(p.yx) / .3);
            // (As bright as can be in the middle, however faint it is.)
            alpha = min(1., 3. * max(far.x, far.y) * c.a) / max(c.a, .00001);
        }
        case 24u: { alpha = rim; rgb_ *= 1. - min(r * r, 1.); }
        case 25u: { alpha = saturate(1. - r * r) / (1. + 4.1 * r * r); }
        case 26u: { alpha = saturate(1. - r * r) / (1. + r * r); rgb_ *= 1. - min(r * r, 1.); }
        case 27u: { alpha = rim * min(r * r, 1.); }
        case 28u: { alpha = saturate(1. - r * r); }
        case 30u, 31u, 34u, 35u: {
            // (A little more than there is of it.)
            alpha = saturate(inside / slope + .8);
            let facing = abs(d.z);
            if kind >= 34u {
                var tile = vec4f(0.);
                if textured {
                    let frame_ = (tiled - 74u) / 10u;
                    let piece = piece_of(max(vec2f(1.), frame.maps[frame_].zw), true);
                    let place = vec2f(vec2u(which >> 7u, which >> 12u) & vec2u(31u)) / 31.;
                    let uv = .5 + (place - .5) * (1. - piece) + .5 * piece * on;
                    switch frame_ {
                        case 0u: { tile = map_at(map0, 0u, uv); }
                        case 1u: { tile = map_at(map1, 1u, uv); }
                        case 2u: { tile = map_at(map2, 2u, uv); }
                        default: { tile = map_at(map3, 3u, uv); }
                    }
                } else {
                    tile = sampled(pt(4) + on * radius);
                }
                rgb_ = tile.rgb / max(tile.a, .00001);
                alpha *= tile.a;
            }
            if cfg.kind == WORLD {
                // (The side that is seen.)
                rgb_ = lit(rgb_, -sign(d.z) * unturned(sun(), a).z);
            } else {
                rgb_ = rgb_ * (.45 + .55 * facing) + .4 * smoothstep(.95, 1., facing);
            }
        }
        case 32u, 33u: {
            var hit: vec4f;
            let from_ = o / (1. + .55 / radius);
            if kind == 32u { hit = cube_hit(from_, d); } else { hit = tetra_hit(from_, d); }
            if hit.w == 0. { discard; }
            if cfg.kind == WORLD {
                rgb_ = lit(rgb_, dot(hit.xyz, unturned(sun(), a)));
            } else {
                // (The eye looks along z: a side towards it has the light in front.)
                rgb_ *= .5 + .35 * pow(abs(dot(hit.xyz, d)), 2.);
            }
        }
        case 37u, 38u, 39u, 40u, 41u: {
            // The picture around it, upside down as in a lens.
            let t = min(r * r, 1.);
            let bent = select(1.09 + .8 * pow(t, 1.3), 1.1 * (1. - t), kind == 37u);
            let tile = sampled(v.origin - p * radius * bent);
            rgb_ = tile.rgb / max(tile.a, .00001);
            alpha = rim * tile.a;
            if kind == 39u || kind == 40u { alpha *= 1. - t; }
            if kind == 40u { rgb_ *= 1. - t; }
            if kind == 41u { alpha *= t * t; }
        }
        case 60u, 61u, 62u, 63u, 64u, 65u, 66u, 67u, 68u, 69u: {
            let t = min(r * r, 1.);
            let bent = select(1.1 * (1. - t), 1.09 + .8 * pow(t, 1.3), kind >= 65u);
            let tile = sampled(v.origin - p * radius * bent);
            rgb_ = tile.rgb / max(tile.a, .00001);
            alpha = rim * tile.a;
            switch (kind - 60u) % 5u {
                case 1u: { rgb_ += t; }
                case 2u: { rgb_ *= 1. - t; }
                case 3u: { alpha *= t * t; }
                case 4u: { alpha *= 1. - t; }
                default: {}
            }
        }
        default: { alpha = rim; }
    }
    alpha = saturate(alpha * c.a);
    if alpha <= 0. { discard; }
    if cfg.limited != 0u { rgb_ = saturate(rgb_); }
    return vec4f(rgb_ * alpha, alpha);
}
// A line a pixel wide, and a wedge with its point behind the way `local` runs.
fn streak(v: Vary, kind: u32) -> vec4f {
    let per = vec2f(length(vec2f(dpdx(v.local.x), dpdy(v.local.x))), length(vec2f(dpdx(v.local.y), dpdy(v.local.y))));
    let half_ = 1. / max(per, vec2f(.000001));
    let p = v.local * half_;
    let ends = saturate(half_.x - .5 - abs(p.x));
    var wide = 0.;
    // (A wedge has its point ahead, a bar is as wide all along; a line is a pixel wide.)
    if kind == u32(SHAPE_WEDGE) { wide = max(0., half_.y - 1.) * saturate(.5 + .5 * p.x / max(half_.x - 1., .5)); }
    if kind == u32(SHAPE_BAR) { wide = max(0., half_.y - 1.); }
    // (In CC Particle World a line is wider where it is not level, as the others are.)
    var across = saturate(1.6 * (wide + .64 - abs(p.y)) + .5);
    if cfg.kind != WORLD && kind == u32(SHAPE_LINE) { across = saturate(1. - abs(p.y)); }
    let alpha = saturate(v.color.a * ends * across);
    if alpha <= 0. { discard; }
    return vec4f(v.color.rgb * alpha, alpha);
}
// A drop: a line that is opaque in the middle and not there at its radius. A clear one
// shows most near its edge.
fn drop_(v: Vary, kind: u32) -> vec4f {
    let per = vec2f(length(vec2f(dpdx(v.local.x), dpdy(v.local.x))), length(vec2f(dpdx(v.local.y), dpdy(v.local.y))));
    let half_ = 1. / max(per, vec2f(.000001));
    let p = v.local * half_;
    let off = vec2f(max(0., abs(p.x) - half_.x + half_.y), p.y) / half_.y;
    let far = dot(off, off);
    if far >= 1. { discard; }
    var alpha = 1. - far;
    if kind == u32(SHAPE_CLEAR_DROP) { 
        let hollow = mix(1., .38, saturate((half_.y - 1.) / 3.));
        alpha = min(1., hollow + 1.6 * far) * saturate(3.4 * alpha);
    }
    alpha = saturate(alpha * v.color.a);
    return vec4f(v.color.rgb * alpha, alpha);
}

// A drop with a head and a tail that comes to nothing, on the side `local` runs to.
fn tear(v: Vary) -> vec4f {
    let per = vec2f(length(vec2f(dpdx(v.local.x), dpdy(v.local.x))), length(vec2f(dpdx(v.local.y), dpdy(v.local.y))));
    let half_ = 1. / max(per, vec2f(.000001));
    let p = v.local * half_;
    let radius = max(half_.y - 1., .001);
    let long = max(2. * (half_.x - half_.y), .001);
    // From the head's middle to the tail's end.
    let along = p.x + .5 * long;
    let part = saturate(along / long);
    let off = vec2f(min(0., along), p.y) / max(radius * (1. - part), .5);
    let far = dot(off, off);
    if far >= 1. { discard; }
    let alpha = saturate(1.6 * (1. - far) * v.color.a);
    return vec4f(v.color.rgb * alpha, alpha);
}
