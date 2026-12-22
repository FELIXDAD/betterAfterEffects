fn bae_unpremultiply(c: vec4f) -> vec4f { return fx_unpremult(c); }
fn soft_alpha(slot: u32, p: vec2f) -> f32 {
    return fx_bilinear(map_a, u.images[1], p, false).a;
}
fn ramp_at(slot: u32, t: f32) -> vec4f { return vec4f(0); }

fn shade(p: vec2f) -> vec4f {
    let base = fx_sample(input_tex, u.images[0], p, false);
    if u.stage == 5u { return vec4f(0,0,0,base.a); }
    let op = Op(u.stage, u32(u.values[203].w), 0u, NO_RAMP, u.values[200], u.values[201],
                u.values[202], u.values[203], u.values[204], u.values[205]);
    let ink = edge_ink(op, p, base.a, vec3f(0));
    if op.kind==0u || op.kind==2u {return base+vec4f(ink.color*ink.alpha,ink.alpha)*(1.-base.a);}
    return lay(base, ink, true, p);
}
