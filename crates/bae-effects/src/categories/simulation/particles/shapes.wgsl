// The shapes of CC Particle Systems II. `p`: from the middle, in pixels; the middle and
// `size`, the radius.
fn sampled(at: vec2f) -> vec4f {
    let q = at - .5;
    let part = q - floor(q);
    let low = floor(q) + .5;
    let above = mix(source_at(low), source_at(low + vec2f(1., 0.)), part.x);
    let below = mix(source_at(low + vec2f(0., 1.)), source_at(low + vec2f(1., 1.)), part.x);
    return mix(above, below, part.y);
}
fn unturned(p: vec3f, a: vec3f) -> vec3f {
    // Back about z, then y, then x.
    let q = vec3f(rot(p.xy, -a.z), p.z);
    let r = vec3f(rot(vec2f(q.x, q.z), a.y), q.y);
    let s = vec3f(r.x, r.z, r.y);
    return vec3f(s.x, rot(s.yz, -a.x));
}
// Where a line from the eye goes into a solid: how far along, and that side's normal.
fn cube_hit(o: vec3f, d: vec3f) -> vec4f {
    let t = (-sign(d) - o) / select(d, vec3f(.000001), abs(d) < vec3f(.000001));
    let near = max(t.x, max(t.y, t.z));
    let hit = abs(o + near * d);
    if max(hit.x, max(hit.y, hit.z)) > 1.0001 { return vec4f(0.); }
    return vec4f(-sign(d) * vec3f(t >= vec3f(near)), 1.);
}
fn tetra_hit(o: vec3f, d: vec3f) -> vec4f {
    let sides = array<vec3f, 4>(vec3f(1., 1., 1.), vec3f(1., -1., -1.), vec3f(-1., 1., -1.), vec3f(-1., -1., 1.));
    var near = -1000.;
    var far = 1000.;
    var normal = vec3f(0.);
    for (var i = 0; i < 4; i++) {
        let n = -sides[i] * .57735027;
        let along = dot(d, n);
        let t = (.57735027 - dot(o, n)) / select(along, .000001, abs(along) < .000001);
        if along < 0. {
            if t > near { near = t; normal = n; }
        } else {
            far = min(far, t);
        }
    }
    return select(vec4f(0.), vec4f(normal, 1.), near <= far);
}
fn shape(v: Vary, kind: u32) -> vec4f {
    let c = v.color;
    let size = max(1. / length(fwidth(v.local)) * 1.41421356, .001);
    // In radii; the sprite goes a pixel, or more, past the radius.
    let past = select(select(1., 1.75, kind >= 30u && kind <= 35u), 2., kind == 22u);
    let radius = max((size - 1.) / past, .001);
    let p = v.local * size / radius;
    let r = length(p);
    let rim = saturate((1. - r) * radius + .5);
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
        case 30u, 31u, 34u, 35u: {
            // Flat: where the eye's line goes through its plane.
            let a = vec3f(v.origin, v.brush.y);
            let o = unturned(vec3f(p, 0.), a);
            let d = unturned(vec3f(0., 0., 1.), a);
            let on = o.xy - d.xy * o.z / select(d.z, .02, abs(d.z) < .02);
            var inside: f32;
            if kind == 30u || kind == 34u {
                inside = min(.5 * (1. + on.y) - abs(on.x), 1. - on.y);
            } else {
                inside = min(1. - abs(on.x), 1. - abs(on.y));
            }
            let slope = max(fwidth(inside), .000001);
            alpha = saturate(inside / slope + .5);
            let facing = abs(d.z);
            if kind >= 34u {
                let tile = sampled(pt(4) + on * radius);
                rgb_ = tile.rgb / max(tile.a, .00001);
                alpha *= tile.a;
            }
            rgb_ = rgb_ * (.45 + .55 * facing) + .4 * smoothstep(.95, 1., facing);
        }
        case 32u, 33u: {
            let a = vec3f(v.origin, v.brush.y);
            let o = unturned(vec3f(p, 0.), a);
            let d = unturned(vec3f(0., 0., 1.), a);
            var hit: vec4f;
            if kind == 32u { hit = cube_hit(o, d); } else { hit = tetra_hit(o, d); }
            if hit.w == 0. { discard; }
            // (The eye looks along z: a side towards it has the light in front.)
            rgb_ *= .5 + .35 * pow(abs(dot(hit.xyz, d)), 2.);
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
    if kind == 48u { wide = max(0., half_.y - 1.) * saturate(.5 + .5 * p.x / max(half_.x - 1., .5)); }
    let alpha = saturate(v.color.a * ends * saturate(wide + 1. - abs(p.y)));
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
