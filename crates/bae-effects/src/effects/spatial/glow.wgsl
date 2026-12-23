// Glow inside its blur (the two ends of shaders/blur.wgsl): the first step
// blurs the bright parts of what it reads, the last one puts the original and
// the glow together. `u.args`: definitions in spatial/mod.rs.

// AE 26.2: phase in whole cycles before the loops, a cycle ending at 1
// rather than wrapping to 0, and the A & B Midpoint m mirrored: half way
// between the colours at 1 - m.
fn glow_ramp(x: f32) -> vec3<f32> {
    let c = (x + u.args[2].x) * u.args[1].w;
    var cycle = fract(c);
    if cycle == 0.0 && c > 0.0 { cycle = 1.0; }
    var t = cycle;
    if u.args[1].z >= 3.0 { t = 1.0 - abs(2.0 * cycle - 1.0); }
    if u.args[1].z == 2.0 || u.args[1].z == 4.0 { t = 1.0 - t; }
    let mid = 1.0 - clamp(u.args[2].y,0.009995,0.990005);
    t = select(0.5 + 0.5*(t-mid)/(1.0-mid), 0.5*t/mid, t<mid);
    return mix(u.args[4].rgb, u.args[3].rgb, t);
}

fn first(c: vec4<f32>) -> vec4<f32> {
    if !FIRST { return c; }
    let alpha_channel = u.args[0].x == 1.0;
    // A & B Colors grade one intensity: the colour's luma (AE 26.2).
    let graded = u.args[1].y == 2.0;
    var signal = select(straight(c),vec3<f32>(c.a),alpha_channel);
    if graded && !alpha_channel { signal = vec3<f32>(luma(straight(c))); }
    let threshold = u.args[0].y;
    // AE's radius-zero ramp opens 16 code values either side of the
    // threshold (the transition narrows at the ends of the 8-bit range). In
    // 32 bpc a colour glow is not capped at 1: white over a 60 % threshold
    // glows 3.69 times as bright (AE 26.2); an alpha glow is.
    let low = max(0.0, threshold - 16.0/255.0);
    let high = min(1.0, threshold + 16.0/255.0);
    let ramp = (signal - low)/(high-low);
    let uncapped = u.args[2].z == 1.0 && !alpha_channel;
    let bright = select(saturate(ramp), max(ramp, vec3<f32>(0.0)), uncapped);
    let a = select(c.a, 1.0, alpha_channel);
    let alpha = select(c.a, bright.r * a, alpha_channel || graded);
    return vec4<f32>(bright*a,alpha);
}

fn chroma(c: vec3<f32>) -> f32 { return max(c.r,max(c.g,c.b))-min(c.r,min(c.g,c.b)); }
fn with_chroma(c: vec3<f32>, s: f32) -> vec3<f32> {
    return (c-min(c.r,min(c.g,c.b)))*(s/max(1e-6,chroma(c)));
}
// The compositor's HSL modes (bae-render composite.wgsl), as AE's.
fn blend_luma(c: vec3<f32>) -> f32 { return dot(c,vec3<f32>(0.30,0.59,0.11)); }
fn with_luma(c: vec3<f32>, y: f32) -> vec3<f32> {
    var v = c+y-blend_luma(c);
    let lo = min(v.r,min(v.g,v.b));
    let hi = max(v.r,max(v.g,v.b));
    if lo<0.0 && y>lo { v=y+(v-y)*(y/(y-lo)); }
    if hi>1.0 && hi>y { v=y+(v-y)*((1.0-y)/(hi-y)); }
    return saturate(v);
}
fn hard_light(b:vec3<f32>,s:vec3<f32>) -> vec3<f32> {
    return select(1.0-2.0*(1.0-b)*(1.0-s),2.0*b*s,s<=vec3<f32>(0.5));
}
fn burn_color(b: vec3<f32>,s: vec3<f32>)->vec3<f32> {
    return select(saturate(1.0-(1.0-b)/max(s,vec3<f32>(1e-6))),vec3<f32>(1),b>=vec3<f32>(1));
}
fn overlap(op:u32,b:vec3<f32>,s:vec3<f32>)->vec3<f32>{
    switch op {
        case 4u: { return b*s; }
        case 6u: { return b+s-b*s; }
        case 7u: { return hard_light(s,b); }
        case 8u: {
            let d=select(sqrt(max(b,vec3<f32>(0))),((16.0*b-12.0)*b+4.0)*b,b<=vec3<f32>(0.25));
            return select(b+(2.0*s-1.0)*(d-b),b-(1.0-2.0*s)*b*(1.0-b),s<=vec3<f32>(0.5));
        }
        case 9u: { return hard_light(b,s); }
        case 10u: { return min(b,s); }
        case 11u: { return max(b,s); }
        case 12u: { return abs(b-s); }
        case 13u: { return with_luma(with_chroma(s,chroma(b)),blend_luma(b)); }
        case 14u: { return with_luma(with_chroma(b,chroma(s)),blend_luma(b)); }
        case 15u: { return with_luma(s,blend_luma(b)); }
        case 16u: { return with_luma(b,blend_luma(s)); }
        case 17u: { return 1.0-burn_color(1.0-b,1.0-s); }
        case 18u: { return burn_color(b,s); }
        case 19u: { return b+s-2.0*b*s; }
        default: { return s; }
    }
}

fn place_original(result:vec4<f32>,orig:vec4<f32>,placement:u32) -> vec4<f32> {
    var color = result;
    if placement == 1u { color = orig + result * (1.0-orig.a); }
    if placement == 2u { color = result + orig * (1.0-result.a); }
    return in_range(color,u.args[2].z != 0.0);
}

// AE 26.2: the glow is the backdrop and the original the source of the Glow
// Operation (Normal shows the original over the glow). Intensity scales the
// glow's straight colour, capped at 1 below 32 bpc, not its alpha. Alpha
// glows and A & B Colors colour the intensity x with the A-B gradient.
fn last(p: vec2<i32>, raw: vec4<f32>) -> vec4<f32> {
    if !LAST { return raw; }
    let orig = original_at(p);
    let k = u.args[0].z;
    var glow: vec4<f32>;
    if u.args[1].y == 2.0 || u.args[0].x == 1.0 {
        let x = saturate(raw.a * k);
        glow = vec4<f32>(glow_ramp(x) * x, x);
    } else {
        let alpha = saturate(raw.a);
        var color = raw.rgb / max(raw.a, 1e-6) * k;
        if u.args[2].z == 0.0 { color = min(color, vec3<f32>(1.0)); }
        glow = vec4<f32>(color * alpha, alpha);
    }
    let placement = u32(u.args[0].w);
    let op = u32(u.args[1].x);
    if op == 1u { return place_original(glow,orig,placement); }
    let s = orig;
    var b = glow;
    // Hue, Saturation, Color, Luminosity: any glow counts as opaque.
    if op>=13u && op<=16u && b.a>0.0 { b = vec4<f32>(straight(b),1.0); }
    if op>=20u && op<=23u {
        var mask=saturate(select(s.a,luma(s.rgb),op==21u || op==23u));
        if op>=22u {mask=1.0-mask;}
        return place_original(b*mask,orig,placement);
    }
    var src_layer = s;
    if op==5u {
        if random(p,0u)>=s.a { return place_original(b,orig,placement); }
        src_layer=vec4<f32>(straight(s),1.0);
    }
    var a=src_layer.a+b.a*(1.0-src_layer.a);
    let blended=overlap(op,straight(b),straight(src_layer));
    var rgb=src_layer.rgb*(1.0-b.a)+b.rgb*(1.0-src_layer.a)+src_layer.a*b.a*blended;
    if op==3u {rgb=src_layer.rgb+b.rgb;}
    if op==24u {rgb=src_layer.rgb+b.rgb*(1.0-src_layer.a);}
    if op==25u {a=min(1.0,src_layer.a+b.a);rgb=src_layer.rgb+straight(b)*(a-src_layer.a);}
    return place_original(vec4<f32>(rgb,a),orig,placement);
}

