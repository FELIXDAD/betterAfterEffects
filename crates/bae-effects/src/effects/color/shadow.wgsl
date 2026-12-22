// `falls`: how fast shadows and highlights fade with brightness (`fall` in
// shadow.rs), linear and squared; `wide`: they look at the brightness around.
struct Params {
    origin:vec2<i32>, shadow_origin:vec2<i32>, highlight_origin:vec2<i32>,
    automatic:u32, histogram:u32, amount:vec2<f32>, wide:vec2<f32>,
    color:f32, contrast:f32, black:f32, white:f32, blend:f32,
    widths:vec2<f32>, falls:vec4<f32>,
}
@group(0) @binding(0) var<uniform> u:Params;
@group(0) @binding(1) var dst:texture_storage_2d<WORKING_FORMAT,write>;
@group(0) @binding(2) var src:texture_2d<f32>;
@group(0) @binding(3) var shadows:texture_2d<f32>;
@group(0) @binding(4) var highlights:texture_2d<f32>;
@group(0) @binding(5) var stats:texture_2d<f32>;

fn luma(c:vec3<f32>)->f32 { return dot(c,vec3<f32>(0.299,0.587,0.114)); }
// The brightness that decides what is shadow and what highlight.
fn bright(c:vec3<f32>)->f32 { return mix(luma(c),max(c.r,max(c.g,c.b)),0.4); }

// Two histograms of 256 levels: every pixel's own brightness (for the
// automatic amounts), and its premultiplied luma (for the clips: AE does not
// stretch the levels of a soft-edged layer whose own colours have no black).
// Transparent pixels are black in both.
var<workgroup> bins:array<atomic<u32>,512>;
@compute @workgroup_size(8,8)
fn histogram(@builtin(global_invocation_id) id:vec3<u32>, @builtin(workgroup_id) group:vec3<u32>, @builtin(local_invocation_index) lane:u32) {
    for(var k=0u;k<8u;k++) { atomicStore(&bins[lane*8u+k],0u); }
    workgroupBarrier();
    let size=textureDimensions(src);
    for(var y=id.y;y<size.y;y+=128u) {
        for(var x=id.x;x<size.x;x+=128u) {
            let c=textureLoad(src,vec2<u32>(x,y),0);
            let own=select(0.,bright(c.rgb)/max(c.a,1e-8),c.a>0.);
            atomicAdd(&bins[u32(round(clamp(own,0.,1.)*255.))],1u);
            atomicAdd(&bins[256u+u32(round(clamp(luma(c.rgb),0.,1.)*255.))],1u);
        }
    }
    workgroupBarrier();
    let row=group.y*16u+group.x;
    for(var half=0u;half<2u;half++) {
        let k=half*256u+lane*4u;
        let counts=vec4<u32>(atomicLoad(&bins[k]),atomicLoad(&bins[k+1u]),atomicLoad(&bins[k+2u]),atomicLoad(&bins[k+3u]));
        textureStore(dst,vec2<u32>(lane+64u*half,row),vec4<f32>(counts)/1024.);
    }
}

var<workgroup> sums:array<vec4<f32>,128>;
@compute @workgroup_size(8,8)
fn percentiles(@builtin(local_invocation_index) lane:u32) {
    for(var half=0u;half<2u;half++) {
        var sum=vec4<f32>(0);
        for(var row=0u;row<256u;row++) { sum+=textureLoad(src,vec2<u32>(lane+64u*half,row),0); }
        sums[lane+64u*half]=sum;
    }
    workgroupBarrier();
    if lane==0u {
        var count=0.; var dark=0.; var light=0.; var all=0.;
        for(var i=0u;i<256u;i++) {
            let n=sums[i/4u][i%4u];
            count+=n;
            dark+=select(0.,n,f32(i)<0.3*255.);
            light+=select(0.,n,f32(i)>0.8*255.);
            all+=sums[64u+i/4u][i%4u];
        }
        var cumulative=0.; var lo=0.; var hi=1.; var last=0u;
        for(var i=0u;i<256u;i++) {
            let n = sums[64u+i/4u][i%4u];
            if n > 0.0 { last = max(last,i); }
            cumulative+=n;
            if u.black>0. && cumulative<all*u.black { lo=f32(i+1u)/255.; }
            if u.white>0. && cumulative<all*(1.-0.5*u.white) { hi=f32(i+1u)/255.; }
        }
        // Black Clip: the level below which that share of the pixels lies goes
        // to black, also when the image has no black (AE 26.2.1: a 64 / 191
        // gray edge turns 64 black). White Clip: measured from the brightest
        // level present (that edge's 191 stays near 191).
        if u.white > 0.0 { hi = min(1.0, hi+1.0-f32(last)/255.0); }
        if hi<=lo { lo=0.; hi=1.; }
        // Auto Amounts: by the share of dark and of bright pixels.
        let shares=vec2<f32>(dark,light)/max(count,1e-8)-0.5;
        let amounts=clamp(vec2<f32>(0.376+2.16*shares.x,0.24+1.5*shares.y),vec2<f32>(0.08,0.04),vec2<f32>(0.65,0.3));
        textureStore(dst,vec2<i32>(0),vec4<f32>(lo,hi,amounts));
    }
}

// AE 26.2.1, measured on gray ramps: how far an amount lifts black, as the
// logarithm of the power that the distance to white is raised to.
fn lift(amount:f32)->f32 {
    return 5.54*min(amount,0.1)+2.68*clamp(amount-0.1,0.,0.15)+1.72*clamp(amount-0.25,0.,0.25)
        +1.656*clamp(amount-0.5,0.,0.25)+1.116*clamp(amount-0.75,0.,0.25);
}
// It fades with the brightness `m`; a wide range faster at a high amount.
fn change(amount:f32,m:f32,fall:vec2<f32>,width:f32)->f32 {
    let l=clamp(m,0.,1.);
    return lift(amount)*exp(-(fall.x*l+fall.y*l*l)*(1.+0.64*width*(amount-0.5)));
}
// The brightness around a pixel, and its own: AE keeps edges.
fn nearby(own:f32,around:f32)->f32 {
    let k=select(0.25,0.35+0.35*around,own<around);
    let v=mix(sqrt(around),sqrt(own),k);
    return v*v;
}

@compute @workgroup_size(8,8)
fn shadow_highlight(@builtin(global_invocation_id) id:vec3<u32>) {
    if any(id.xy>=textureDimensions(dst)) { return; }
    let xy=vec2<i32>(id.xy);
    let c=textureLoad(src,xy+u.origin,0);
    let stats_value=select(vec4<f32>(0,1,0,0),textureLoad(stats,vec2<i32>(0),0),u.histogram!=0u);
    // The clips stretch the levels before the shadows and highlights are
    // adjusted: the darkest pixels stay black (AE 26.2.1, gray edges).
    // Values above white stay (32 bpc).
    let lo=stats_value.x;
    let range=max(stats_value.y-lo,1e-6);
    let alpha=max(c.a,1e-8);
    let rgb=max((c.rgb/alpha-lo)/range,vec3<f32>(0));
    let l=luma(rgb);
    let own=bright(rgb);
    // What is transparent around a pixel is dark, what is as transparent as
    // the pixel is not.
    let under=max(c.a,0.05);
    let near_s=textureLoad(shadows,xy+u.shadow_origin,0);
    let near_h=textureLoad(highlights,xy+u.highlight_origin,0);
    let around=clamp(vec2<f32>(bright(max(near_s.rgb-lo*near_s.a,vec3<f32>(0))),
                               bright(max(near_h.rgb-lo*near_h.a,vec3<f32>(0))))/(range*under),vec2<f32>(0),vec2<f32>(1));
    let m=select(vec2<f32>(own),vec2<f32>(nearby(own,around.x),nearby(own,around.y)),u.wide>vec2<f32>(0));
    let amount=select(u.amount,stats_value.zw,u.automatic!=0u);
    let up=change(amount.x,m.x,u.falls.xy,u.widths.x);
    let down=change(amount.y,1.-m.y,u.falls.zw,u.widths.y);
    let bounded=clamp(l,0.,1.);
    var tone=clamp(1.-pow(1.-bounded,exp(up))+pow(bounded,exp(down))-bounded,0.,1.)+max(l-1.,0.);
    if u.contrast!=0. && tone<1. {
        let power=exp(1.22*u.contrast*exp(-11.7*(tone-0.5)*(tone-0.5)));
        tone=select(1.-0.5*pow(2.-2.*tone,power),0.5*pow(2.*tone,power),tone<0.5);
    }
    // Colour Correction works where the tone changed.
    let changed=1.-exp(-(up+down));
    let chroma=(rgb-l)*(1.+select(u.color,3.3*u.color,u.color>0.)*changed);
    let low=min(min(chroma.r,chroma.g),chroma.b);
    let high=max(max(chroma.r,chroma.g),chroma.b);
    let limit=min(tone/max(-low,1e-6),max(1.-tone,0.)/max(high,1e-6));
    let correction=tone+chroma*select(clamp(limit,0.,1.),1.,l>1.);
    textureStore(dst,xy,vec4<f32>(mix(correction,rgb,u.blend)*c.a,c.a));
}
