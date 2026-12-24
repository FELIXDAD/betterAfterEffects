// Shadow/Highlight as AE 26.2.1 computes it (measured on ramps, colour cubes
// and noise; `tests/ae/categories/color.md` has the numbers).
// `origin`: the output's place in the input. `size`: the texels of `src` that
// are of the image; the texture can be larger. `small`: the size of the small
// picture, one texel of `stride` × `stride` of the input's. `wide`: shadows and
// highlights look at the brightness around. `shapes`: the powers of `share`
// for each. `colour`: how much the colour follows, `power`: of the midtones.
// `lifts`: how often shadows and highlights double their power (`lifted`).
// `alike`: both look at the same distance around.
// `step`: how many pixels lie between those the histograms count, both ways;
// `counted`: whether there are any histograms (2: for Temporal Smoothing).
struct Params {
    origin:vec2<i32>, size:vec2<u32>, small:vec2<u32>, stride:u32, automatic:u32,
    lifts:vec2<f32>, wide:vec2<f32>, shapes:vec4<f32>,
    colour:f32, power:f32, black:f32, white:f32, blend:f32,
    step:u32, counted:u32, alike:u32, store:u32,
}
@group(0) @binding(0) var<uniform> u:Params;
@group(0) @binding(1) var dst:texture_storage_2d<WORKING_FORMAT,write>;
@group(0) @binding(2) var src:texture_2d<f32>;
@group(0) @binding(3) var shadows:texture_2d<f32>;
@group(0) @binding(4) var highlights:texture_2d<f32>;
@group(0) @binding(5) var stats:texture_2d<f32>;

fn luma(c:vec3<f32>)->f32 { return dot(c,vec3<f32>(0.299,0.587,0.114)); }
fn highest(c:vec3<f32>)->f32 { return max(c.r,max(c.g,c.b)); }
fn straight(c:vec4<f32>)->vec3<f32> { return c.rgb/max(c.a,1e-8); }
// The brightness that decides what is shadow and what is highlight.
fn brightness(c:vec3<f32>)->f32 { return clamp(0.5*(luma(c)+highest(c)),0.,1.); }

// Four histograms of 256 levels: red, green, blue (for the clips) and the
// brightness (for the automatic amounts). Transparent pixels are black.
var<workgroup> bins:array<atomic<u32>,1024>;
fn level(v:f32)->u32 { return u32(round(clamp(v,0.,1.)*255.)); }
@compute @workgroup_size(8,8)
fn histogram(@builtin(global_invocation_id) id:vec3<u32>, @builtin(workgroup_id) group:vec3<u32>, @builtin(local_invocation_index) lane:u32) {
    for(var k=0u;k<16u;k++) { atomicStore(&bins[lane*16u+k],0u); }
    workgroupBarrier();
    for(var y=id.y*u.step;y<u.size.y;y+=128u*u.step) {
        for(var x=id.x*u.step;x<u.size.x;x+=128u*u.step) {
            let c=textureLoad(src,vec2<u32>(x,y),0);
            // (That little is a transparent pixel that has a colour all the same:
            // kept_colors.wgsl.)
            let rgb=select(c.rgb,straight(c),c.a<=1./8192.);
            atomicAdd(&bins[level(rgb.r)],1u);
            atomicAdd(&bins[256u+level(rgb.g)],1u);
            atomicAdd(&bins[512u+level(rgb.b)],1u);
            atomicAdd(&bins[768u+level(select(0.,brightness(straight(c)),c.a>0.))],1u);
        }
    }
    workgroupBarrier();
    let row=group.y*16u+group.x;
    for(var part=0u;part<4u;part++) {
        let k=part*256u+lane*4u;
        let counts=vec4<u32>(atomicLoad(&bins[k]),atomicLoad(&bins[k+1u]),atomicLoad(&bins[k+2u]),atomicLoad(&bins[k+3u]));
        textureStore(dst,vec2<u32>(lane+64u*part,row),vec4<f32>(counts)/1024.);
    }
}

// The line from `a` to `b` at `x`.
fn line(x:f32,a:vec2<f32>,b:vec2<f32>)->f32 { return mix(a.y,b.y,clamp((x-a.x)/(b.x-a.x),0.,1.)); }
// How much a pixel of brightness `v` (0–255) asks for shadows, and how much for
// highlights, in the automatic amounts (measured on pictures of two grays).
fn asks(v:f32)->vec2<f32> {
    let dark=array<vec2<f32>,10>(vec2(0.,1.),vec2(16.,0.896),vec2(32.,0.69),vec2(48.,0.482),vec2(64.,0.403),
        vec2(80.,0.29),vec2(96.,0.223),vec2(112.,0.08),vec2(160.,0.006),vec2(255.,0.001));
    var i=0u;
    for(var n=1u;n<9u;n++) { if v>=dark[n].x { i=n; } }
    return vec2<f32>(line(v,dark[i],dark[i+1u]),clamp((v/255.-0.65)/0.35,0.,1.));
}
fn amounts(asked:vec2<f32>)->vec2<f32> {
    let shadow=0.07+0.58*pow(clamp(3.162*(asked.x-0.219),0.,1.),1.155);
    // Shadows at their most leave no highlights to look after.
    if shadow>0.635 { return vec2<f32>(shadow,0.03); }
    let to=array<vec2<f32>,11>(vec2(0.,0.03),vec2(0.295,0.03),vec2(0.308,0.05),vec2(0.32,0.17),vec2(0.33,0.22),vec2(0.36,0.23),
        vec2(0.39,0.25),vec2(0.46,0.27),vec2(0.486,0.29),vec2(0.502,0.3),vec2(1.,0.3));
    var i=0u;
    for(var n=1u;n<10u;n++) { if asked.y>=to[n].x { i=n; } }
    return vec2<f32>(shadow,line(asked.y,to[i],to[i+1u]));
}
// How often an amount doubles the power (`lifted`): `doublings` in shadow.rs.
fn doublings(amount:f32)->f32 {
    let n=array<vec2<f32>,13>(vec2(0.,0.),vec2(0.01,0.1918),vec2(0.02,0.294),vec2(0.05,0.5176),vec2(0.1,0.7962),
        vec2(0.15,1.0215),vec2(0.2,1.1936),vec2(0.25,1.3499),vec2(0.3,1.4948),vec2(0.4,1.7595),vec2(0.5,2.),
        vec2(0.75,2.5322),vec2(1.,3.));
    var i=0u;
    for(var k=1u;k<12u;k++) { if amount>=n[k].x { i=k; } }
    return line(amount,n[i],n[i+1u]);
}
var<workgroup> sums:array<vec4<f32>,256>;
// Of each histogram: the level below which it has Black Clip's share of the
// pixels, the one above which it has White Clip's, and how many there are.
var<workgroup> ends:array<vec3<f32>,4>;
var<workgroup> asked:array<vec2<f32>,64>;
@compute @workgroup_size(8,8)
fn percentiles(@builtin(local_invocation_index) lane:u32) {
    for(var part=0u;part<4u;part++) {
        var sum=vec4<f32>(0);
        for(var row=0u;row<256u;row++) { sum+=textureLoad(src,vec2<u32>(lane+64u*part,row),0); }
        sums[lane+64u*part]=sum;
    }
    workgroupBarrier();
    if lane<4u {
        let first=lane*64u;
        var all=0.;
        for(var i=0u;i<64u;i++) { all+=dot(sums[first+i],vec4<f32>(1)); }
        let black=all*u.black; let white=all*(1.-u.white);
        var below=0.; var low=0.; var high=0.;
        for(var i=0u;i<64u;i++) {
            // The counts up to and with each of four levels.
            let n=sums[first+i];
            let upto=below+vec4<f32>(n.x,n.x+n.y,n.x+n.y+n.z,dot(n,vec4<f32>(1)));
            low+=dot(select(vec4<f32>(0),vec4<f32>(1),upto<vec4<f32>(black)),vec4<f32>(1));
            high+=dot(select(vec4<f32>(0),vec4<f32>(1),upto<vec4<f32>(white)),vec4<f32>(1));
            below=upto.w;
        }
        ends[lane]=vec3<f32>(low,high,all);
    }
    workgroupBarrier();
    // The automatic amounts go by the brightness, black where the clip would
    // have it.
    let least=min(ends[3].x,254.);
    var partial=vec2<f32>(0);
    for(var k=0u;k<4u;k++) {
        let v=max(f32(lane*4u+k)-least,0.)*255./(255.-least);
        partial+=sums[192u+lane][k]*asks(v);
    }
    asked[lane]=partial;
    workgroupBarrier();
    if lane==0u {
        var sum=vec2<f32>(0);
        for(var i=0u;i<64u;i++) { sum+=asked[i]; }
        let amount=amounts(sum/max(ends[3].z,1e-8));
        // The clips stretch all channels alike. Black Clip: the lowest of the
        // three levels. White Clip: the highest, and at least the share itself.
        var lo=min(ends[0].x,min(ends[1].x,ends[2].x))/255.;
        var hi=max(1.-u.white,min(max(ends[0].y,max(ends[1].y,ends[2].y))/255.,1.));
        if hi<=lo { lo=0.; hi=1.; }
        if u.counted==2u {
            // For `smooth_levels.wgsl`: the amounts, and after the clips the
            // share of the pixels at each brightness.
            textureStore(dst,vec2<i32>(0),vec4<f32>(amount,0.,1.));
            textureStore(dst,vec2<i32>(1,0),vec4<f32>(lo,hi,0.,1.));
        } else {
            textureStore(dst,vec2<i32>(0),vec4<f32>(lo,hi,doublings(amount.x),doublings(amount.y)));
        }
    }
    if u.counted==2u {
        for(var k=0u;k<4u;k++) {
            let share=sums[192u+lane][k]/max(ends[3].z,1e-8);
            textureStore(dst,vec2<u32>(2u+lane*4u+k,0u),vec4<f32>(vec3<f32>(share),1.));
        }
    }
}

// The clips of this frame (`src`) and the smoothed amounts (`shadows`), as
// `percentiles` has them of one frame.
@compute @workgroup_size(8,8)
fn smoothed(@builtin(local_invocation_index) lane:u32) {
    if lane!=0u { return; }
    let amount=textureLoad(shadows,vec2<i32>(0),0).xy;
    let clips=textureLoad(src,vec2<i32>(1,0),0).xy;
    textureStore(dst,vec2<i32>(0),vec4<f32>(clips,doublings(amount.x),doublings(amount.y)));
}

// The brightness around a pixel comes from a small picture (one pixel of 4 × 4,
// not their mean): a Gaussian that counts each pixel there by how near its
// brightness is (deviation 0.5) without making up for what it so leaves out, so
// dark and light next to each other both count as darker. For b and o from −0.5
// to 0.5, e^(−2(b−o)²) = e^(−2b²) e^(−2o²) e^(4bo), and e^(4bo) is a cubic in
// 4bo to 0.002: four plain Gaussians (`plan_gaussian` between `around_terms`
// and `around_sum`) give the same.
@compute @workgroup_size(8,8)
fn around_terms(@builtin(global_invocation_id) id:vec3<u32>) {
    if any(id.xy>=u.small) { return; }
    let c=textureLoad(src,min(id.xy*u.stride,u.size-1u),0);
    let v=select(0.,brightness(straight(c)),c.a>0.);
    let b=v-0.5;
    textureStore(dst,id.xy,v*exp(-2.*b*b)*vec4<f32>(1.,b,b*b,b*b*b));
}
@compute @workgroup_size(8,8)
fn around_sum(@builtin(global_invocation_id) id:vec3<u32>) {
    if any(id.xy>=u.small) { return; }
    let c=textureLoad(src,min(id.xy*u.stride,u.size-1u),0);
    let b=select(0.,brightness(straight(c)),c.a>0.)-0.5;
    let x=4.*b;
    // The nearest cubic to e^x, for x from −1 to 1 and with weight e^−|x|.
    let terms=vec4<f32>(0.997048,0.9966*x,0.538005*x*x,0.178602*x*x*x);
    // AE's whole numbers lose about two percent.
    let sum=0.98*exp(-2.*b*b)*dot(terms,textureLoad(shadows,id.xy,0));
    textureStore(dst,id.xy,vec4<f32>(vec3<f32>(sum),1.));
}
// The small picture at full size: its first and last pixels lie on the image's.
fn around(t:texture_2d<f32>,xy:vec2<i32>)->f32 {
    let last=vec2<f32>(u.small-1u);
    let p=clamp(vec2<f32>(xy)*last/vec2<f32>(max(u.size,vec2<u32>(2u))-1u),vec2<f32>(0),last);
    let i=vec2<i32>(p); let f=fract(p); let j=min(i+1,vec2<i32>(u.small)-1);
    return mix(mix(textureLoad(t,i,0).r,textureLoad(t,vec2<i32>(j.x,i.y),0).r,f.x),
        mix(textureLoad(t,vec2<i32>(i.x,j.y),0).r,textureLoad(t,j,0).r,f.x),f.y);
}

// What an amount adds to each channel at its fullest: q is its distance to
// white (to black for highlights), and becomes q, q², q⁴ or q⁸, or a mix.
fn lifted(q:vec3<f32>,n:f32)->vec3<f32> {
    let i=min(floor(n),2.);
    var p=q;
    if i>=1. { p*=p; }
    if i>=2. { p*=p; }
    return q-mix(p,p*p,n-i);
}
// How much of it a pixel gets at a distance `m` from black (from white).
fn share(m:f32,shape:vec2<f32>)->f32 {
    return 1.-pow(max(1.-pow(clamp(1.-m,0.,1.),shape.x),0.),shape.y);
}
// Midtone Contrast: each channel to and from the middle.
fn contrasted(v:vec3<f32>)->vec3<f32> {
    let low=0.5*pow(max(2.*v,vec3<f32>(0)),vec3<f32>(u.power));
    let high=1.-0.5*pow(max(2.-2.*v,vec3<f32>(0)),vec3<f32>(u.power));
    return select(high,low,v<vec3<f32>(0.5));
}

@compute @workgroup_size(8,8)
fn shadow_highlight(@builtin(global_invocation_id) id:vec3<u32>) {
    if any(id.xy>=textureDimensions(dst)) { return; }
    let xy=vec2<i32>(id.xy)+u.origin;
    let c=textureLoad(src,xy,0);
    let measured=select(vec4<f32>(0.,1.,0.,0.),textureLoad(stats,vec2<i32>(0),0),u.counted!=0u);
    let plain=straight(c);
    // The clips come first, but what is shadow is judged before them. Values
    // above white stay (32 bpc), and those the clips put out of range keep
    // their colour until it is made to fit.
    let rgb=(plain-measured.x)/max(measured.y-measured.x,1e-6);
    let l=luma(rgb);
    let own=brightness(plain);
    let lifts=select(u.lifts,measured.zw,u.automatic!=0u);
    let inside=clamp(rgb,vec3<f32>(0),vec3<f32>(1));
    var v=inside;
    var m=own;
    if u.wide.x>0. && (lifts.x>0. || u.alike!=0u) { m=around(shadows,xy); }
    if lifts.x>0. { v+=share(m,u.shapes.xy)*lifted(1.-inside,lifts.x); }
    if lifts.y>0. {
        if u.alike==0u {
            m=own;
            if u.wide.y>0. { m=around(highlights,xy); }
        }
        v-=share(1.-m,u.shapes.zw)*lifted(inside,lifts.y);
    }
    if u.power!=1. {
        let t=luma(v); let bell=4.*t*(1.-t);
        v+=bell*bell*(contrasted(v)-v);
    }
    // All of it only decides the brightness; the colour stays, fuller the more
    // that changed, and paler where it does not fit.
    let was=luma(inside);
    let now=clamp(luma(v),0.,1.);
    let changed=1.-min(was,now)/max(max(was,now),1e-6);
    // What is above white in 32 bpc stays there (AE cuts it off).
    let above=max(luma(plain)-1.,0.);
    let tone=now+above;
    let chroma=(rgb-l)*(1.+u.colour*changed*(1.+changed*(0.3+0.6*changed)));
    let low=min(min(chroma.r,chroma.g),chroma.b);
    let high=highest(chroma);
    let limit=min(tone/max(-low,1e-6),max(1.-tone,0.)/max(high,1e-6));
    let correction=tone+chroma*select(clamp(limit,0.,1.),1.,above>0.);
    // No more than a half float holds: the clips stretch bright pixels too.
    let most=vec3<f32>(65504.);
    let a=select(c.a,0.,c.a<=1./8192.);
    let result=vec4<f32>(clamp(mix(correction,plain,u.blend)*a,-most,most),a);
    textureStore(dst,vec2<i32>(id.xy),fx_stored(result,u.store));
}
