struct Frame {
    src: vec4<i32>,
    aux: vec4<i32>,
    out: vec4<i32>,
    flags: vec2<u32>,
    // 1 over the size of `src`'s texture.
    texel: vec2<f32>,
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

// `src` between its pixels: repeating its edge pixels, or fading to nothing
// within a pixel beyond them. `pass.rs` has `src_inside`: `bilinear` where the
// texture cannot be filtered, or one read by the hardware.
fn src_at(pos: vec2<f32>, repeats: bool) -> vec4<f32> {
    let inside = clamp(pos, vec2<f32>(f.src.xy), vec2<f32>(f.src.zw - 1));
    let color = src_inside(inside);
    if repeats { return color; }
    let near = saturate(1.0 - abs(pos - inside));
    return color * (near.x * near.y);
}

fn store(p: vec2<i32>, color: vec4<f32>) {
    var c = color;
    if f.flags.x == 0u {
        let a = saturate(c.a);
        c = vec4<f32>(clamp(c.rgb,vec3<f32>(0),vec3<f32>(a)),a);
    }
    textureStore(dst,p-f.out.xy,c);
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
    // exp(-0.5 (i step_px / sigma)^2), each from the one before.
    let fall = exp(-0.5 * step_px * step_px / (sigma * sigma));
    var ratio = fall;
    var w = 1.0;
    let repeats = f.arg[0].w > 0.0;
    for (var i = 1; i <= taps; i++) {
        w *= ratio;
        ratio *= fall * fall;
        let d = f32(i) * step_px * f.arg[0].xy;
        sum += w * (src_at(vec2<f32>(p) - d, repeats) + src_at(vec2<f32>(p) + d, repeats));
        norm += 2.0 * w;
    }
    store(p,sum/norm);
}

fn turned(v:vec2f, by:vec2f) -> vec2f {
    return vec2f(v.x*by.x-v.y*by.y, v.x*by.y+v.y*by.x);
}

// CC Radial Blur's Types: 1 and 2 zoom to one side, 5 and 7 turn to one side
// (half a turn at 100), 3 and 6 do so to both; 2 and 7 fade. They find nothing
// past the edges.
fn swept(p:vec2i, kind:u32) -> vec4f {
    let center=f.arg[0].xy-0.5;
    let v=vec2<f32>(p)-center;
    let spin=f.arg[0].w==1.0;
    let span=select(f.arg[0].z/200.0,radians(f.arg[0].z)*1.8,spin);
    let n=clamp(i32(ceil(length(v)*abs(span)*f.arg[1].z)),1,256);
    let phase=select(0.5,random(p,u32(f.arg[1].y)),f.arg[1].y!=0.0);
    // Each sample's place from the one before: turned about the centre, or
    // moved along the ray.
    let trails=kind==1u || kind==2u || kind==5u || kind==7u;
    let first=select(phase/f32(n)-0.5,-phase/f32(n),trails)*span;
    let step=select(1.0,-1.0,trails)*span/f32(n);
    var ray=v*(1.0+first);
    var turn=vec2f(1.0,0.0);
    var slide=v*step;
    if spin {
        ray=turned(v,vec2f(cos(first),sin(first)));
        turn=vec2f(cos(step),sin(step));
        slide=vec2f(0);
    }
    let fades=kind==2u || kind==7u;
    var sum=vec4f(0);
    var norm=0.0;
    for(var i=0;i<n;i++){
        let weight=select(1.0,1.0-(f32(i)+phase)/f32(n),fades);
        sum+=weight*src_at(center+ray,false);
        norm+=weight;
        ray=turned(ray,turn)+slide;
    }
    return sum/max(norm,1e-6);
}

// Any of 2^32, unlike the next pixel's and the next seed's.
fn scattered(p: vec2i, seed: u32) -> u32 {
    var h = u32(p.x) * 0x9e3779b9u ^ u32(p.y) * 0x85ebca6bu ^ seed * 0xc2b2ae35u;
    h = (h ^ (h >> 15u)) * 0x2c1b3c6du;
    h = (h ^ (h >> 12u)) * 0x297a2d39u;
    return h ^ (h >> 15u);
}

// Radial Blur (AE 26.2.1, read off ramps and points): 1024 places on the way
// around the centre, or to and from it, half of them to each side. A pixel
// takes n of them, every 1024/n-th from a random one on, starting over past the
// last. arg[0] = (centre, the whole way: radians, or a share of the distance;
// 1 = around), arg[1] = (samples per pixel from the centre, samples at most,
// seed).
@compute @workgroup_size(8,8)
fn radial(@builtin(global_invocation_id) id:vec3<u32>) {
    let p=f.out.xy+vec2<i32>(id.xy);
    if any(p>=f.out.zw){return;}
    let center=f.arg[0].xy-0.5;
    let v=vec2f(p)-center;
    let n=clamp(i32(f.arg[1].x*(length(v)+1.8)),4,i32(f.arg[1].y));
    let every=1024/n;
    let start=i32(scattered(p,u32(f.arg[1].z))>>22u);
    let before_end=(1023-start)/every+1;
    // The first place, the one after the last, and the way between two.
    let way=vec3f(vec2f(f32(start),f32(start+before_end*every-1024))-512.0,f32(every))/1024.0*f.arg[0].z;
    var ray=v*(1.0+way.x);
    var over=v*(1.0+way.y);
    var turn=vec2f(1.0,0.0);
    var slide=v*way.z;
    if f.arg[0].w==1.0 {
        ray=turned(v,vec2f(cos(way.x),sin(way.x)));
        over=turned(v,vec2f(cos(way.y),sin(way.y)));
        turn=vec2f(cos(way.z),sin(way.z));
        slide=vec2f(0.0);
    }
    // Those past the last come first: the pixels next to each other then read
    // next to each other all the way.
    let started_over=max(n-before_end,0);
    var at=over;
    var sum=vec4f(0.0);
    for(var i=0;i<n;i++){
        if i==started_over {at=ray;}
        // AE reads at sixteenths of a pixel.
        sum+=src_at(floor((center+at)*16.0)/16.0,true);
        at=turned(at,turn)+slide;
    }
    store(p,sum/f32(n));
}

@compute @workgroup_size(8,8)
fn cc_radial(@builtin(global_invocation_id) id:vec3<u32>) {
    let p=f.out.xy+vec2<i32>(id.xy);
    if any(p>=f.out.zw){return;}
    store(p,swept(p,u32(f.arg[1].w)));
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

// Matte Choker (choker.rs), of the alpha only. arg[0] = (reach of the softness or 0,
// 1 down or 0 across, 1 for the levels too); arg[1], arg[2]: what a pixel gets from
// each distance when both blurs are on the layer; arg[3]: the levels' ends, whether
// aux is straight.
fn matte_alpha(p: vec2<i32>) -> f32 {
    return load(src, f.src, p).a;
}

// One blur along `axis`: of what is on the layer.
fn matte_soft(p: vec2<i32>, axis: vec2<i32>, n: i32) -> f32 {
    var sum = 0.0;
    var norm = 0.0;
    for (var i = -n; i <= n; i++) {
        let q = p + axis * i;
        if any(q < f.src.xy) || any(q >= f.src.zw) { continue; }
        let t = f32(i) / f.arg[0].x;
        let w = max(exp(-2.4 * t * t) - 0.0907180, 0.0);
        sum += w * matte_alpha(q);
        norm += w;
    }
    return sum / norm;
}

@compute @workgroup_size(8,8)
fn matte_choke(@builtin(global_invocation_id) id:vec3<u32>) {
    let p = f.out.xy + vec2<i32>(id.xy);
    if any(p >= f.out.zw) { return; }
    let args = f.arg[0];
    let axis = select(vec2<i32>(1, 0), vec2<i32>(0, 1), args.y > 0.0);
    var alpha = 0.0;
    if args.x <= 0.0 {
        alpha = matte_alpha(p);
    } else {
        let n = i32(ceil(args.x)) - 1;
        let far = axis * (2 * n);
        if all(p - far >= f.src.xy) && all(p + far < f.src.zw) {
            for (var d = -2 * n; d <= 2 * n; d++) {
                let k = u32(abs(d));
                alpha += f.arg[1u + k / 4u][k % 4u] * matte_alpha(p + axis * d);
            }
        } else {
            var norm = 0.0;
            for (var i = -n; i <= n; i++) {
                let q = p + axis * i;
                if any(q < f.src.xy) || any(q >= f.src.zw) { continue; }
                let t = f32(i) / args.x;
                let w = max(exp(-2.4 * t * t) - 0.0907180, 0.0);
                alpha += w * matte_soft(q, axis, n);
                norm += w;
            }
            alpha /= norm;
        }
    }
    if args.z == 0.0 {
        store(p, vec4<f32>(0.0, 0.0, 0.0, alpha));
        return;
    }
    let ends = f.arg[3].xy;
    alpha = saturate((alpha - ends.x) / (ends.y - ends.x));
    // A straight picture's own colours; of the others, black where it had nothing.
    let original = load(aux, f.aux, p);
    let rgb = select(straight(original), original.rgb, f.arg[3].z > 0.0);
    store(p, vec4<f32>(rgb * alpha, alpha));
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
