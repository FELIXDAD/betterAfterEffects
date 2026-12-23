fn point(id: u32) -> vec2f { return u.values[id].xy; }
fn perpendicular(v: vec2f) -> vec2f { return vec2f(-v.y, v.x); }
fn warped(p: vec2f) -> vec4f {
    return fx_bilinear(input_tex, u.images[0], p, false);
}

// As AE's plug-in: Amount is of a quarter of the layer's diagonal, or of half the
// distance from Base to Top. Bend goes on straight past Top.
fn bend(p: vec2f) -> vec2f {
    let axis = point(4u) - point(5u);
    let span = length(axis);
    if span < 0.001 { return p; }
    let dir = axis / span;
    let t = dot(p - 0.5 - point(5u), dir) / span;
    let ramp = saturate(1.0 - abs(2.0*t - 1.0));
    var shape = 0.0;
    switch u32(value(2u)) {
        case 2u: { shape = smoothstep(0.0, 1.0, ramp); }
        case 3u: { shape = ramp; }
        case 4u: { shape = smoothstep(0.0, 1.0, t); }
        default: { shape = select(max(t, 0.0) * max(t, 0.0), 2.0*t - 1.0, t > 1.0); }
    }
    let diagonal = length(vec2f(u.layer.zw - u.layer.xy));
    let unit = select(diagonal * 0.0025, span * 0.005, enabled(3u));
    return p - perpendicular(dir) * value(1u) * unit * shape;
}

// CC Blobbylize as AE 26.2.1. What is over Cut Away stays, its edge smooth. The surface
// is the logarithm of how much it is over; it shows what lies downhill, by up to a
// tenth of the layer's diagonal (a quarter more to the right and down, a quarter less
// to the left and up), and is lit like CC Glass.
fn blob_relief(p: vec2f) -> f32 { return log(max(cc_height(p) - value(5u) * 0.01, 1e-4)); }
fn blob(p: vec2f) -> vec4f {
    if !has(0u) { return warped(p); }
    let right = vec2f(1.0, 0.0);
    let down = right.yx;
    let here = cc_height(p);
    let grade = 0.5 * vec2f(cc_height(p + right) - cc_height(p - right), cc_height(p + down) - cc_height(p - down));
    let corner = 0.25 * (here + cc_height(p - right) + cc_height(p - down) + cc_height(p - right - down));
    let over = corner - value(5u) * 0.01;
    // (Flat at Cut Away is not over it.)
    let coverage = select(saturate(0.5 + over / max(length(grade), 1e-4)), 0.0, max(over, length(grade)) < 1e-5);
    if coverage <= 0.0 { return vec4f(0.0); }
    let slope = 2.0 * u.scale * vec2f(blob_relief(p + right) - blob_relief(p - right), blob_relief(p + down) - blob_relief(p - down));
    let normal = normalize(vec3f(-slope, 1.0));
    let size = vec2f(u.layer.zw - u.layer.xy);
    let moved = normal.xy * 0.1 * length(size);
    let own = p - 0.5 - vec2f(u.layer.xy);
    let last = size - 1.0;
    var seen = own + moved * select(vec2f(0.75), vec2f(1.25), moved > vec2f(0.0));
    // Past an edge it turns back.
    seen = select(seen, -own - 1.2 * moved, seen < vec2f(0.0));
    seen = select(seen, 2.0 * last - own - 1.75 * moved, seen > last);
    let c = warped(clamp(seen, vec2f(0.0), last) + 0.5 + vec2f(u.layer.xy)) * coverage;
    if lit_by_scene(22u) {
        return output(surface_lights(p, normal, fx_unpremult(c).rgb, value(16u) * 0.01, value(17u) * 0.01, value(18u) * 0.01, value(19u), value(20u) * 0.01), c.a);
    }
    let up = value(11u) * 0.01;
    let angle = radians(value(13u));
    var light = vec3f(vec2f(sin(angle), -cos(angle)) * (1.0 - abs(up)), up);
    if value(10u) == 2.0 { light = vec3f(point(12u) - (p - 0.5), 0.5 * (size.x + size.y) * up); }
    let l = normalize(light + vec3f(0.0, 0.0, 1e-5));
    let facing = dot(normal, l);
    let rgb = u.values[9].rgb * value(8u) * 0.01;
    let shine = pow(max(0.0, 2.0 * facing * normal.z - l.z), 1.0 / max(0.001, value(19u))) * value(18u) * 0.01;
    let lit = c.rgb * (value(16u) * 0.01 + max(0.0, facing) * value(17u) * 0.01 * rgb) + rgb * mix(vec3f(c.a), c.rgb, value(20u) * 0.01) * shine;
    return output(fx_unpremult(vec4f(lit, c.a)).rgb, c.a);
}

// As AE's plug-in: toward a knot, or away from it, by Amount (a twentieth of it with
// Finer Controls) of the layer's diagonal; Falloff widens the calm around the knot.
fn vortex(p:vec2f, knot:vec2f, amount:f32) -> vec2f {
    let d = (p-0.5-knot)/u.scale;
    let falloff = value(8u);
    let reach = amount*select(1.0,0.05,enabled(1u))*(0.4+0.8*falloff)*length(vec2f(u.layer.zw-u.layer.xy));
    return d*reach/(dot(d,d)+pow(32.0,2.0*falloff));
}
fn flow_position(p:vec2f) -> vec2f {
    let size = vec2f(u.layer.zw-u.layer.xy);
    var q = p + vortex(p,point(2u),value(3u)) + vortex(p,point(4u),value(5u));
    if enabled(6u) {
        // Mirrored at the first pixel and at the last but one.
        let origin=vec2f(u.layer.xy);
        let last=max(size-2.0,vec2f(1.0));
        let at=abs(q-0.5-origin)%(2.0*last);
        q=origin+last-abs(last-at)+0.5;
    }
    return q;
}
fn flow(p:vec2f) -> vec4f {
    if value(3u)==0.0 && value(5u)==0.0 { return warped(p); }
    if value(7u)==1.0 { return fx_sample(input_tex,u.images[0],flow_position(p),false); }
    if value(7u)==2.0 { return warped(flow_position(p)); }
    let d=vec2f(0.25);
    return 0.25*(warped(flow_position(p-d))+warped(flow_position(p+d))
        +warped(flow_position(p+vec2f(d.x,-d.y)))+warped(flow_position(p+vec2f(-d.x,d.y))));
}

// As AE's plug-in: the Pulse Level goes out from the center and takes the Time Span to
// the farthest corner of the layer. The picture moves by the wave's slope over 8 pixels.
fn ripple(p:vec2f) -> vec4f {
    let center=point(1u);
    let v=p-0.5-center;
    let corner=max(abs(vec2f(u.layer.xy)-center),abs(vec2f(u.layer.zw)-center));
    let far=max(1.0,length(corner));
    let r=length(v);
    let amplitude=value(4u)*0.000025;
    if enabled(5u) {
        // How high the wave is, in all four channels.
        let bump=saturate(0.5+pulse(r/far)*amplitude);
        return output(vec3f(bump),bump);
    }
    let slope=(pulse(max(r-4.0,0.0)/far)-pulse((r+4.0)/far))*far*0.125;
    return warped(p+v/max(r,0.001)*slope*amplitude*u.scale);
}

// The level when what is now `age` of the way to the corner set out: the last 64 slots
// hold four each, the newest first.
fn pulse(age:f32) -> f32 {
    let at=saturate(age)*255.0;
    let i=min(u32(at),254u);
    return mix(pulse_at(i),pulse_at(i+1u),at-f32(i));
}
fn pulse_at(i:u32) -> f32 { return u.values[169u+i/4u][i%4u]; }

fn slant(p:vec2f) -> vec4f {
    let amount=value(1u)*0.01;
    let angle=amount*1.5707963;
    let sy=value(3u)*0.01*select(cos(angle),1.0,enabled(2u));
    if abs(sy)<0.00001 { return vec4f(0); }
    let y=(p.y-point(4u).y)/sy;
    let q=vec2f(p.x+y*select(sin(angle),amount,enabled(2u)),point(4u).y+y);
    let c=warped(q);
    if enabled(5u) { return output(u.values[6].rgb,c.a); }
    return c;
}
// As AE's plug-in: what is drawn along grows from nothing a radius before From to
// all of it at To, and back to nothing a radius past it. Classic lets go across
// the stroke on its own, the other tips with the distance from To.
fn smear(p:vec2f) -> vec2f {
    let start=point(1u);
    let delta=(point(2u)-start)*value(3u)*0.01;
    let span=length(delta);
    let radius=value(4u)*u.scale;
    if span<0.001 || radius<=0.0 { return p; }
    let dir=delta/span;
    let d=p-0.5-start;
    let along=dot(d,dir);
    let across=abs(dot(d,perpendicular(dir)))/radius;
    let lacking=select((along-span)/radius,(span-along)/(span+radius),along<=span);
    let t=max(1.0-length(vec2f(lacking,across)),0.0);
    var weight=0.0;
    switch u32(value(5u)) {
        case 2u: { weight=smoothstep(0.0,1.0,t); }
        case 3u: { weight=smoothstep(0.0,1.0,t*t); }
        case 4u: { weight=t*t; }
        default: { weight=smoothstep(0.0,1.0,1.0-lacking)*smoothstep(0.0,1.0,1.0-across); }
    }
    return p-delta*weight;
}
// As AE's plug-in: a side moves away the most in the middle between the points and
// next to the line, and not at all as far from it as the points are apart.
fn split(p:vec2f, second:f32) -> vec4f {
    let axis=point(2u)-point(1u);
    let span=length(axis);
    if span<0.001 { return warped(p); }
    let dir=axis/span;
    let n=perpendicular(dir);
    let d=p-0.5-point(1u);
    let h=dot(d,n);
    let along=smoothstep(0.0,1.0,1.0-abs(2.0*dot(d,dir)/span-1.0));
    let away=select(second,value(3u),h>=0.0)*0.005*span*along*smoothstep(0.0,1.0,1.0-abs(h)/span);
    let side=select(-1.0,1.0,h>=0.0);
    return warped(p-n*side*away)*saturate(1.0+(abs(h)-away)*0.70710678);
}
fn evaluate(p:vec2f) -> vec4f {
    switch u.stage {
        case 0u: { return warped(bend(p)); }
        case 1u: { return blob(p); }
        case 2u: { return flow(p); }
        case 3u: { return ripple(p); }
        case 4u: { return slant(p); }
        case 5u: { return warped(smear(p)); }
        case 6u: { return split(p,value(3u)); }
        default: { return split(p,value(4u)); }
    }
}
