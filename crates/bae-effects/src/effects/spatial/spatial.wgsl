struct Frame {
    src: vec4<i32>,
    aux: vec4<i32>,
    out: vec4<i32>,
    flags: vec4<u32>,
    arg: array<vec4<f32>, 6>,
}
@group(0) @binding(0) var<uniform> f: Frame;
@group(0) @binding(1) var src: texture_2d<f32>;
@group(0) @binding(2) var aux: texture_2d<f32>;
@group(0) @binding(3) var dst: texture_storage_2d<WORKING_FORMAT, write>;

fn load(tex: texture_2d<f32>, rect: vec4<i32>, p: vec2<i32>) -> vec4<f32> {
    if any(p < rect.xy) || any(p >= rect.zw) { return vec4<f32>(0); }
    return textureLoad(tex, p - rect.xy, 0);
}

fn bilinear(tex: texture_2d<f32>, rect: vec4<i32>, pos: vec2<f32>) -> vec4<f32> {
    let p = vec2<i32>(floor(pos));
    let t = fract(pos);
    let top = mix(load(tex,rect,p),load(tex,rect,p+vec2<i32>(1,0)),t.x);
    let bottom = mix(load(tex,rect,p+vec2<i32>(0,1)),load(tex,rect,p+1),t.x);
    return mix(top,bottom,t.y);
}

fn store(p: vec2<i32>, color: vec4<f32>) {
    var c = color;
    if f.flags.x == 0u {
        let a = saturate(c.a);
        c = vec4<f32>(clamp(c.rgb,vec3<f32>(0),vec3<f32>(a)),a);
    }
    textureStore(dst,p-f.out.xy,c);
}

fn straight(c: vec4<f32>) -> vec3<f32> {
    return c.rgb / select(1.0,c.a,c.a>0.0);
}

fn random(p:vec2<i32>, seed:u32) -> f32 {
    var h = u32(p.x)*0x9e3779b9u ^ u32(p.y)*0x85ebca6bu ^ seed;
    h = (h ^ (h >> 16u)) * 0x7feb352du;
    return f32(h >> 8u) / 16777216.0;
}

// The cardinal large-radius path runs in the shared Gaussian pyramid.
@compute @workgroup_size(8,8)
fn directional(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = f.out.xy + vec2<i32>(id.xy);
    if any(p >= f.out.zw) { return; }
    let sigma = max(0.001, f.arg[0].z);
    let radius = ceil(3.0 * sigma);
    let taps = min(i32(radius), 72);
    let step_px = radius / f32(taps);
    var sum = load(src,f.src,p);
    var norm = 1.0;
    for (var i = 1; i <= taps; i++) {
        let x = f32(i) * step_px;
        let w = exp(-0.5 * x * x / (sigma * sigma));
        let d = x * f.arg[0].xy;
        var a=vec2f(p)-d;
        var b=vec2f(p)+d;
        if f.arg[0].w>0.0 {
            a=clamp(a,vec2f(f.src.xy),vec2f(f.src.zw-1));
            b=clamp(b,vec2f(f.src.xy),vec2f(f.src.zw-1));
        }
        sum+=w*(bilinear(src,f.src,a)+bilinear(src,f.src,b));
        norm += 2.0 * w;
    }
    store(p,sum/norm);
}

struct Radial {
    center: vec2f,
    v: vec2f,
    spin: bool,
    span: f32,
    n: i32,
    phase: f32,
}

fn radial_params(p: vec2i) -> Radial {
    let center=f.arg[0].xy-0.5;
    let v=vec2<f32>(p)-center;
    let spin=f.arg[0].w==1.0;
    let span=select(f.arg[0].z/200.0,radians(f.arg[0].z),spin);
    let kind=u32(f.arg[1].w);
    // AE's Spin (26.2 impulse responses) takes a sample per pixel of arc in
    // both qualities; Low at most 20, at positions jittered per pixel.
    let ae_spin=kind==0u && spin;
    let density=select(select(select(0.5,1.0,f.arg[1].x==2.0),1.0,ae_spin),f.arg[1].z,kind!=0u);
    var n=clamp(i32(ceil(length(v)*abs(span)*density)),1,256);
    let capped=ae_spin && f.arg[1].x!=2.0 && n>20;
    if capped {n=20;}
    let phase=select(0.5,random(p,u32(f.arg[1].y)),f.arg[1].y!=0.0 || kind==6u || capped);
    return Radial(center, v, spin, span, n, phase);
}

fn radial_position(r: Radial, offset: f32) -> vec2f {
    var ray = r.v * (1.0 + r.span * offset);
    if r.spin {
        let a = offset * r.span;
        ray = vec2f(r.v.x*cos(a)-r.v.y*sin(a), r.v.x*sin(a)+r.v.y*cos(a));
    }
    return clamp(r.center+ray, vec2f(f.src.xy), vec2f(f.src.zw-1));
}

@group(0) @binding(4) var linear_sampler: sampler;

// One hardware bilinear lookup per original sample. Clamp to the image
// before normalising by the backing texture, which can have pool padding.
@compute @workgroup_size(8,8)
fn radial_linear(@builtin(global_invocation_id) id: vec3u) {
    let p = f.out.xy + vec2i(id.xy);
    if any(p >= f.out.zw) { return; }
    let r = radial_params(p);
    let inv_size = 1.0 / vec2f(textureDimensions(src));
    var sum = vec4f(0);
    for (var i = 0; i < r.n; i++) {
        let t = (f32(i) + r.phase) / f32(r.n);
        let pos = radial_position(r, t - 0.5);
        let uv = (pos - vec2f(f.src.xy) + 0.5) * inv_size;
        sum += textureSampleLevel(src, linear_sampler, uv, 0.0);
    }
    store(p, sum / f32(r.n));
}

@compute @workgroup_size(8,8)
fn radial(@builtin(global_invocation_id) id:vec3<u32>) {
    let p=f.out.xy+vec2<i32>(id.xy);
    if any(p>=f.out.zw){return;}
    let r = radial_params(p);
    let kind=u32(f.arg[1].w);
    let blend=u32(f.arg[2].x);
    var sum=vec4f(0);
    var norm=0.0;
    for(var i=0;i<r.n;i++){
        let t=(f32(i)+r.phase)/f32(r.n);
        var offset=t-0.5;
        if kind==1u || kind==2u {offset=-t;}
        let c=bilinear(src,f.src,radial_position(r, offset));
        let weight=select(1.0,1.0-t,kind==2u || kind==7u);
        if blend==2u {sum=max(sum,c);}
        else if blend==3u {sum=select(min(sum,c),c,i==0);}
        else {sum+=c*weight;norm+=weight;}
    }
    store(p,sum/select(max(norm,1e-6),1.0,blend==2u || blend==3u));
}

// Integrate fractional coverage on each axis before expanding the block grid.
fn mosaic_input(p:vec2<i32>) -> vec4<f32> {
    // AE Mosaic has an integer (up to 16 bpc) working range.
    let c = textureLoad(src,p,0);
    let a = saturate(c.a);
    return vec4<f32>(clamp(c.rgb,vec3<f32>(0),vec3<f32>(a)),a);
}
fn overlap_1d(i: i32, lo: f32, hi: f32) -> f32 {
    return min(f32(i+1), hi) - max(f32(i), lo);
}

@compute @workgroup_size(8, 8)
fn mosaic_rows(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = vec2<i32>(id.xy);
    if any(p >= f.out.zw) { return; }
    let width = f32(f.src.z - f.src.x) / f.arg[0].x;
    let lo = f32(p.x) * width;
    let hi = min(f32(f.src.z - f.src.x), f32(p.x+1) * width);
    var sum = vec4<f32>(0);
    for (var x = i32(floor(lo)); x < i32(ceil(hi)); x++) {
        sum += overlap_1d(x, lo, hi) * mosaic_input(vec2<i32>(x,p.y));
    }
    store(p, sum / (hi-lo));
}

@compute @workgroup_size(8, 8)
fn mosaic_cells(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = vec2<i32>(id.xy);
    if any(p >= f.out.zw) { return; }
    let height = f32(f.src.w) / f.arg[0].y;
    let lo = f32(p.y) * height;
    let hi = min(f32(f.src.w), f32(p.y+1) * height);
    var sum = vec4<f32>(0);
    for (var y = i32(floor(lo)); y < i32(ceil(hi)); y++) {
        sum += overlap_1d(y, lo, hi) * textureLoad(src, vec2<i32>(p.x, y), 0);
    }
    store(p, sum / (hi-lo));
}

fn cell_color(cell:vec2<i32>, grid:vec2<i32>, size:vec2<i32>) -> vec4<f32> {
    if any(cell < vec2(0)) || any(cell >= grid) { return vec4(0.); }
    if f.arg[0].z != 0.0 {
        // AE Sharp Colors picks the last texel covered by the cell.
        let last = ((cell+1)*size-1)/grid;
        return mosaic_input(last);
    }
    return textureLoad(aux,cell,0);
}

@compute @workgroup_size(8,8)
fn mosaic_output(@builtin(global_invocation_id) id:vec3<u32>) {
    let p = f.out.xy + vec2<i32>(id.xy);
    if any(p >= f.out.zw) { return; }
    let size = f.src.zw-f.src.xy;
    let grid = vec2<i32>(f.arg[0].xy);
    let pos = p-f.src.xy;
    // Best filters one destination pixel using the integer block width. The
    // resulting footprint can cross the outside edge as well as an inner seam.
    let block = vec2<f32>(size) / vec2<f32>(grid);
    let center = (vec2<f32>(pos) + 0.5) / block;
    let width = 1. / floor(block);
    let cell = vec2<i32>(floor(center - 0.5 * width));
    let next = cell + 1;
    let frac = saturate((center + 0.5 * width - vec2<f32>(next)) / width);
    let a = cell_color(cell,grid,size);
    if all(frac == vec2(0.)) { store(p, a); return; }
    let b = cell_color(vec2<i32>(next.x,cell.y),grid,size);
    let c = cell_color(vec2<i32>(cell.x,next.y),grid,size);
    let d = cell_color(next,grid,size);
    store(p,mix(mix(a,b,frac.x),mix(c,d,frac.x),frac.y));
}

@compute @workgroup_size(8,8)
fn unsharp(@builtin(global_invocation_id) id:vec3<u32>) {
    let p=f.out.xy+vec2<i32>(id.xy);
    if any(p>=f.out.zw){return;}
    let c=load(src,f.src,p);
    let detail=straight(c)-straight(load(aux,f.aux,p));
    let luma=dot(detail,vec3<f32>(0.299,0.587,0.114));
    let threshold = f.arg[0].y;
    let channel_detail = sign(detail) * max(abs(detail)-threshold, vec3<f32>(0));
    let color_detail = detail * max(0.0,1.0-threshold/max(abs(luma),1e-6));
    let correction = select(channel_detail,color_detail,f.arg[0].z!=0.0);
    store(p,vec4<f32>(c.rgb+correction*f.arg[0].x*c.a,c.a));
}

@compute @workgroup_size(8,8)
fn shadow(@builtin(global_invocation_id) id:vec3<u32>) {
    let p=f.out.xy+vec2<i32>(id.xy);
    if any(p>=f.out.zw){return;}
    let a=bilinear(aux,f.aux,vec2<f32>(p)-f.arg[0].xy).a*f.arg[0].z;
    let shadow_color=vec4<f32>(f.arg[1].rgb*a,a);
    let c=select(load(src,f.src,p),vec4<f32>(0),f.arg[0].w!=0.0);
    store(p,c+shadow_color*(1.0-c.a));
}

fn luma(c: vec3<f32>) -> f32 { return dot(c,vec3<f32>(0.299,0.587,0.114)); }

// AE 26.2: phase in whole cycles before the loops, a cycle ending at 1
// rather than wrapping to 0, and the A & B Midpoint m mirrored: half way
// between the colours at 1 - m.
fn glow_ramp(x: f32) -> vec3<f32> {
    let c = (x + f.arg[2].x) * f.arg[1].w;
    var cycle = fract(c);
    if cycle == 0.0 && c > 0.0 { cycle = 1.0; }
    var t = cycle;
    if f.arg[1].z >= 3.0 { t = 1.0 - abs(2.0 * cycle - 1.0); }
    if f.arg[1].z == 2.0 || f.arg[1].z == 4.0 { t = 1.0 - t; }
    let mid = 1.0 - clamp(f.arg[2].y,0.009995,0.990005);
    t = select(0.5 + 0.5*(t-mid)/(1.0-mid), 0.5*t/mid, t<mid);
    return mix(f.arg[4].rgb, f.arg[3].rgb, t);
}

@compute @workgroup_size(8,8)
fn glow_extract(@builtin(global_invocation_id) id:vec3<u32>) {
    let p = f.out.xy + vec2<i32>(id.xy);
    if any(p >= f.out.zw) { return; }
    let c = load(src,f.src,p);
    let alpha_channel = f.arg[0].x == 1.0;
    // A & B Colors grade one intensity: the colour's luma (AE 26.2).
    let graded = f.arg[1].y == 2.0;
    var signal = select(straight(c),vec3<f32>(c.a),alpha_channel);
    if graded && !alpha_channel { signal = vec3<f32>(luma(straight(c))); }
    let threshold = f.arg[0].y;
    // AE's radius-zero ramp opens 16 code values either side of the
    // threshold (the transition narrows at the ends of the 8-bit range). In
    // 32 bpc a colour glow is not capped at 1: white over a 60 % threshold
    // glows 3.69 times as bright (AE 26.2); an alpha glow is.
    let low = max(0.0, threshold - 16.0/255.0);
    let high = min(1.0, threshold + 16.0/255.0);
    let ramp = (signal - low)/(high-low);
    let uncapped = f.arg[2].z == 1.0 && !alpha_channel;
    let bright = select(saturate(ramp), max(ramp, vec3<f32>(0.0)), uncapped);
    let a = select(c.a, 1.0, alpha_channel);
    let alpha = select(c.a, bright.r * a, alpha_channel || graded);
    store(p,vec4<f32>(bright*a,alpha));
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

fn place_original(p:vec2<i32>,result:vec4<f32>,orig:vec4<f32>,placement:u32) {
    var color = result;
    if placement == 1u { color = orig + result * (1.0-orig.a); }
    if placement == 2u { color = result + orig * (1.0-result.a); }
    store(p,color);
}

// AE 26.2: the glow is the backdrop and the original the source of the Glow
// Operation (Normal shows the original over the glow). Intensity scales the
// glow's straight colour, capped at 1 below 32 bpc, not its alpha. Alpha
// glows and A & B Colors colour the intensity x with the A-B gradient.
@compute @workgroup_size(8,8)
fn glow_composite(@builtin(global_invocation_id) id:vec3<u32>) {
    let p = f.out.xy+vec2<i32>(id.xy);
    if any(p>=f.out.zw) { return; }
    let orig = load(src,f.src,p);
    let raw = load(aux,f.aux,p);
    let k = f.arg[0].z;
    var glow: vec4<f32>;
    if f.arg[1].y == 2.0 || f.arg[0].x == 1.0 {
        let x = saturate(raw.a * k);
        glow = vec4<f32>(glow_ramp(x) * x, x);
    } else {
        let alpha = saturate(raw.a);
        var color = raw.rgb / max(raw.a, 1e-6) * k;
        if f.arg[2].z == 0.0 { color = min(color, vec3<f32>(1.0)); }
        glow = vec4<f32>(color * alpha, alpha);
    }
    let placement = u32(f.arg[0].w);
    let op = u32(f.arg[1].x);
    if op == 1u { place_original(p,glow,orig,placement); return; }
    let s = orig;
    var b = glow;
    // Hue, Saturation, Color, Luminosity: any glow counts as opaque.
    if op>=13u && op<=16u && b.a>0.0 { b = vec4<f32>(straight(b),1.0); }
    if op>=20u && op<=23u {
        var mask=saturate(select(s.a,luma(s.rgb),op==21u || op==23u));
        if op>=22u {mask=1.0-mask;}
        place_original(p,b*mask,orig,placement);return;
    }
    var src_layer = s;
    if op==5u {
        if random(p,0u)>=s.a { place_original(p,b,orig,placement); return; }
        src_layer=vec4<f32>(straight(s),1.0);
    }
    var a=src_layer.a+b.a*(1.0-src_layer.a);
    let blended=overlap(op,straight(b),straight(src_layer));
    var rgb=src_layer.rgb*(1.0-b.a)+b.rgb*(1.0-src_layer.a)+src_layer.a*b.a*blended;
    if op==3u {rgb=src_layer.rgb+b.rgb;}
    if op==24u {rgb=src_layer.rgb+b.rgb*(1.0-src_layer.a);}
    if op==25u {a=min(1.0,src_layer.a+b.a);rgb=src_layer.rgb+straight(b)*(a-src_layer.a);}
    place_original(p,vec4<f32>(rgb,a),orig,placement);
}

@compute @workgroup_size(8,8)
fn matte_choke(@builtin(global_invocation_id) id:vec3<u32>) {
    let p=f.out.xy+vec2<i32>(id.xy);
    if any(p>=f.out.zw) { return; }
    let args=f.arg[0];
    let vertical=args.w>0.0;
    let axis=select(vec2<i32>(1,0),vec2<i32>(0,1),vertical);
    let r=select(0,i32(ceil(args.x+2.0)),args.x>0.0);
    let sigma=max(0.45,select(0.35*args.x+0.2,0.25*args.x+0.98,args.x>8.0));
    var sum=load(src,f.src,p);
    var norm=1.0;
    for(var i=1;i<=r;i++) {
        var w=exp(-0.5*f32(i*i)/(sigma*sigma));
        let a=p-axis*i;
        let b=p+axis*i;
        // Measured impulse weights at the default radius.
        if args.x==4.0 {
            let weights=array<f32,7>(63.0,52.0,31.0,11.0,2.0,0.0,0.0);
            w=weights[u32(i)]/weights[0];
        }
        sum+=w*(load(src,f.src,a)+load(src,f.src,b));
        norm+=w*(f32(all(a>=f.src.xy))+f32(all(b<f.src.zw)));

    }
    let b=sum/norm;
    if !vertical {store(p,b); return;}
    let width=clamp(2.0*floor(255.0*args.z),1.0,255.0);
    // The full-width ramp passes continuous alpha through. Narrow ramps use
    // the integer threshold center of the matte levels control.
    let threshold=(b.a*255.0-127.0-255.0*args.y)/width+0.5;
    let alpha=saturate(select(threshold,b.a-args.y,width==255.0));
    let original=load(aux,f.aux,p);
    store(p,vec4<f32>(select(straight(b),straight(original),original.a>0.0)*alpha,alpha));
}

// Linear Wipe (arg[0].x = 0), Venetian Blinds (1) and Radial Wipe (2): the
// hard matte, with antialiased edges. AE 26.2 feathers it with a three-pass
// box blur. arg[0] = (kind, completion, angle in radians, blind width),
// arg[1] = the layer's rect, arg[3] = Radial Wipe's (centre, start angle in
// radians, wipe: 1 clockwise, 2 counterclockwise, 3 both).
fn wipe_coverage(p: vec2<f32>) -> f32 {
    let t = f.arg[0].y;
    if t >= 1.0 { return 0.0; }
    if f.arg[0].x == 2.0 {
        let q = p - f.arg[3].xy;
        let tau = 6.28318530718;
        var turns = fract((atan2(q.x, -q.y) - f.arg[3].z) / tau);
        if f.arg[3].w == 2.0 { turns = fract(-turns); }
        if f.arg[3].w == 3.0 { turns = fract(turns + 0.5 * t); }
        // Signed distance to the nearer bounding ray, including the start seam.
        let inside = turns < t;
        let a = select(min(turns - t, 1.0 - turns), min(turns, t - turns), inside);
        let d = length(q) * sin(min(a * tau, tau * 0.25));
        return saturate(0.5 + select(d, -d, inside));
    }
    let angle = f.arg[0].z;
    let size = f.arg[1].zw - f.arg[1].xy;
    let center = 0.5 * (f.arg[1].xy + f.arg[1].zw);
    if f.arg[0].x == 0.0 {
        let dir = vec2<f32>(sin(angle), -cos(angle));
        let span = dot(abs(dir), size);
        let dist = dot(p - center, dir) - (t - 0.5) * span;
        return floor(saturate(0.5 + dist) * 16.0) / 16.0;
    }
    let dir = vec2<f32>(cos(angle), sin(angle));
    let width = max(0.0001, f.arg[0].w);
    // AE's integer-aligned edges cover about 143/255 and 112/255 of a
    // pixel. Apply the measured 1/16 px phase in layer space before rotation.
    let coord = dot(p - center - (0.5 + 1.0 / 16.0), dir);
    // Use the normalized coordinate only to pick the nearest slat. Measure
    // both edge distances in pixels so a rounded phase cannot move an edge.
    let slat = floor(coord / width - t * 0.5 + 0.5);
    let local = coord - slat * width;
    return saturate(0.5 + max(-local, local - width * t));
}

@compute @workgroup_size(8,8)
fn wipe_matte(@builtin(global_invocation_id) id:vec3<u32>) {
    let p=f.out.xy+vec2<i32>(id.xy);
    if any(p>=f.out.zw){return;}
    store(p,vec4<f32>(wipe_coverage(vec2<f32>(p)+0.5)));
}

// The layer times its feathered matte (aux), or its hard matte (arg[2].x = 1).
@compute @workgroup_size(8,8)
fn wipe_apply(@builtin(global_invocation_id) id:vec3<u32>) {
    let p=f.out.xy+vec2<i32>(id.xy);
    if any(p>=f.out.zw){return;}
    let m=select(load(aux,f.aux,p).a,wipe_coverage(vec2<f32>(p)+0.5),f.arg[2].x!=0.0);
    store(p,load(src,f.src,p)*m);
}

// CC Radial Fast Blur (AE 26.2): a recursive filter along each ray from the
// centre, one pixel per step: Standard out = (1 - k) in + k prev; Brightest
// out = max(in, (1 - k) in + k prev); Darkest the same on 1 - in. Each
// pixel's step is the map x -> max(A, C + w x); maps compose by doubling,
// a pass joining each pixel's map with the one s pixels nearer the centre
// (C alone is Standard). arg[0] = (centre, s, w = k^s), arg[1] = (zoom: 1
// standard, 2 brightest, 3 darkest; 1 on the first pass; 1 on the last pass;
// k), arg[2].x = role: 0 C step (src C), 1 A step (src A, aux C), 2 final
// (src A, aux C).
fn fast_in(c: vec4<f32>) -> vec4<f32> {
    return select(c, 1.0 - c, f.arg[1].x == 3.0);
}

fn fast_c(c: vec4<f32>) -> vec4<f32> {
    return select(c, (1.0 - f.arg[1].w) * fast_in(c), f.arg[1].y != 0.0);
}

fn fast_a(c: vec4<f32>) -> vec4<f32> {
    return select(c, fast_in(c), f.arg[1].y != 0.0);
}

@compute @workgroup_size(8,8)
fn radial_fast(@builtin(global_invocation_id) id:vec3<u32>) {
    let p=f.out.xy+vec2<i32>(id.xy);
    if any(p>=f.out.zw){return;}
    let v=vec2<f32>(p)-(f.arg[0].xy-0.5);
    let len=length(v);
    let s=f.arg[0].z;
    let role=f.arg[2].x;
    // The ray starts at the centre: nothing beyond it.
    let reach=len>0.0 && s<=len+0.5;
    let q=vec2<f32>(p)-s*v/max(len,1e-6);
    // Weight the steps reached; near the centre fewer pixels share it.
    let total=1.0-pow(f.arg[1].w,floor(len+0.5)+1.0);
    var out:vec4<f32>;
    if role==0.0 {
        out=fast_c(load(src,f.src,p));
        if reach {out+=f.arg[0].w*fast_c(bilinear(src,f.src,q));}
        if f.arg[1].z!=0.0 && f.arg[1].x==1.0 {out/=total;}
    } else if role==1.0 {
        out=fast_a(load(src,f.src,p));
        if reach {out=max(out,fast_c(load(aux,f.aux,p))+f.arg[0].w*fast_a(bilinear(src,f.src,q)));}
    } else {
        out=max(load(src,f.src,p),load(aux,f.aux,p)/total);
        if f.arg[1].x==3.0 {out=1.0-out;}
    }
    store(p,out);
}
