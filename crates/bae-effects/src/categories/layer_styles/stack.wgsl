// The Layer Styles of one layer, bottom to top, in one pass: every step works
// on the pixel the step before left, so nothing is stored in between. Blurred
// silhouettes and gradients come ready made. The distance to the outline is
// found here, in workgroup memory, up to REACH texels away; wider strokes and
// glows read it from an image.
struct Stack {
    input: FxImage,
    back: FxImage,
    matte: FxImage,
    field: FxImage,
    soft: array<FxImage,6>,
    roi: vec4i,
    work: vec4f,
    // Shares of the red, green and blue channels.
    channels: vec4f,
    count: u32,
    // How far to look for the outline; 0 when no style asks here.
    reach: u32,
    flags: u32,
    float_depth: u32,
    time: f32,
    fps: f32,
    opacity: f32,
    matte_mode: u32,
    // Blend If: pairs for this layer and the one below, `range_count` of them.
    ranges: array<vec4f,8>,
    range_count: u32,
    ops: array<Op,12>,
}
const HAS_BACK=1u;
const HAS_MATTE=2u;
const HAS_FIELD=4u;
const MIX=8u;
const KEEP_ALPHA=16u;
const CROP=32u;

@group(0) @binding(0) var<uniform> u: Stack;
@group(0) @binding(1) var input_tex: texture_2d<f32>;
@group(0) @binding(2) var back_tex: texture_2d<f32>;
@group(0) @binding(3) var matte_tex: texture_2d<f32>;
@group(0) @binding(4) var field_tex: texture_2d<f32>;
@group(0) @binding(5) var soft_0: texture_2d<f32>;
@group(0) @binding(6) var soft_1: texture_2d<f32>;
@group(0) @binding(7) var soft_2: texture_2d<f32>;
@group(0) @binding(8) var soft_3: texture_2d<f32>;
@group(0) @binding(9) var soft_4: texture_2d<f32>;
@group(0) @binding(10) var soft_5: texture_2d<f32>;
@group(0) @binding(11) var ramp_0: texture_2d<f32>;
@group(0) @binding(12) var ramp_1: texture_2d<f32>;
@group(0) @binding(13) var ramp_2: texture_2d<f32>;
@group(0) @binding(14) var out_tex: texture_storage_2d<WORKING_FORMAT, write>;

const SIDE=16u;
const REACH=8u;
const LANES=256u;
const NOWHERE=1e5;
var<workgroup> alphas: array<f32,1156>; // SIDE + 2 * REACH + 2, squared
var<workgroup> seeds: array<vec2f,1024>; // SIDE + 2 * REACH, squared
var<workgroup> seen: atomic<u32>;

fn bae_unpremultiply(c: vec4f) -> vec4f { return fx_unpremult(c); }
fn has(flag: u32) -> bool { return (u.flags & flag)!=0u; }
fn settle(c: vec4f) -> vec4f {
    if u.float_depth!=0u {return c;}
    let alpha=clamp(c.a,0.,1.);
    return vec4f(clamp(c.rgb,vec3f(0),vec3f(alpha)),alpha);
}

fn soft_alpha(slot: u32, p: vec2f) -> f32 {
    switch slot {
        case 0u: {return fx_bilinear(soft_0,u.soft[0],p,false).a;}
        case 1u: {return fx_bilinear(soft_1,u.soft[1],p,false).a;}
        case 2u: {return fx_bilinear(soft_2,u.soft[2],p,false).a;}
        case 3u: {return fx_bilinear(soft_3,u.soft[3],p,false).a;}
        case 4u: {return fx_bilinear(soft_4,u.soft[4],p,false).a;}
        default: {return fx_bilinear(soft_5,u.soft[5],p,false).a;}
    }
}
fn ramp_at(slot: u32, t: f32) -> vec4f {
    switch slot {
        case 0u: {return style_gradient(t,ramp_0);}
        case 1u: {return style_gradient(t,ramp_1);}
        default: {return style_gradient(t,ramp_2);}
    }
}

// Colour, gradient and satin overlays (kinds 5, 6 and 7).
fn coat_ink(op: Op, p: vec2f, shape: f32) -> Ink {
    var color=op.color;
    var coverage=shape;
    if op.kind==6u {
        let axis=op.light;
        let v=(p-op.geometry.xy)/max(op.geometry.zw,vec2f(0.001));
        let t=dot(v,axis.xy);
        var f=0.5+t;
        switch u32(axis.w) {
            case 2u: {f=length(v)*2.;}
            case 3u: {f=fract(atan2(v.y,v.x)/6.2831853-atan2(axis.y,axis.x)/6.2831853+1.);}
            case 4u: {f=abs(t)*2.;}
            case 5u: {f=2.*(abs(t)+abs(dot(v,vec2f(-axis.y,axis.x))));}
            default: {}
        }
        if axis.z!=0. {f=1.-f;}
        color=ramp_at(op.ramp,f);
    }
    if op.kind==7u {
        let d=op.geometry.xy;
        let satin=abs(soft_alpha(op.soft,p+d)-soft_alpha(op.soft,p-d));
        coverage*=select(satin,1.-satin,op.geometry.z!=0.);
    }
    return Ink(color.rgb,saturate(coverage*op.options.x*color.a),op.mode);
}

fn stroke_ink(op: Op, shape: f32, near: vec3f) -> Ink {
    let distance=select(1e6,length(near.xy),near.z>0.5)*select(1.,-1.,shape>=0.5);
    let width=op.geometry.x;
    var range=vec2f(0,width);
    if op.geometry.y==2. {range=vec2f(-width,0);}
    if op.geometry.y==3. {range=vec2f(-width,width)*0.5;}
    let coverage=saturate(distance-range.x+0.5)*saturate(range.y-distance+0.5);
    return Ink(op.color.rgb,coverage*op.options.x*op.color.a,op.mode);
}

fn blend_range(v: f32, limits: vec4f) -> f32 {
    let low=select(select(0.,1.,v>=limits.x),saturate((v-limits.x)/max(limits.y-limits.x,1e-7)),limits.y>limits.x);
    let high=select(select(0.,1.,v<=limits.w),saturate((limits.w-v)/max(limits.w-limits.z,1e-7)),limits.w>limits.z);
    return low*high;
}

// The styled layer over what is below it: matte, opacity, Blend If, channels.
fn finish(styled: vec4f, back: vec4f, source: vec4f, p: vec2f) -> vec4f {
    var weight=u.opacity;
    if has(HAS_MATTE) {
        let matte=fx_sample(matte_tex,u.matte,p,false);
        var m=select(matte.a,dot(matte.rgb,vec3f(0.299,0.587,0.114)),u.matte_mode>=3u);
        if u.matte_mode==2u || u.matte_mode==4u {m=1.-m;}
        weight*=saturate(m);
    }
    if u.range_count>0u {
        let src=fx_unpremult(source).rgb;
        let dst=fx_unpremult(back).rgb;
        let luma=vec3f(.299,.587,.114);
        let sv=vec4f(dot(src,luma),src);
        let dv=vec4f(dot(dst,luma),dst);
        for(var i=0u;i<u.range_count;i++) {
            weight*=blend_range(sv[i],u.ranges[2u*i])*blend_range(dv[i],u.ranges[2u*i+1u]);
        }
    }
    var merged=mix(back,styled,weight);
    let rgb=mix(fx_unpremult(back).rgb,fx_unpremult(merged).rgb,u.channels.rgb);
    if has(KEEP_ALPHA) {merged.a=back.a;}
    return settle(vec4f(rgb*merged.a,merged.a));
}

// Modes that also change a pixel they lay nothing on.
fn stencil(mode: u32) -> bool { return mode>=37u && mode<=41u; }

fn stack(p: vec2f, near: vec3f) -> vec4f {
    var back=vec4f(0);
    if has(HAS_BACK) {back=fx_sample(back_tex,u.back,p,false);}
    if has(CROP) && (any(p<u.work.xy) || any(p>=u.work.zw)) {return settle(back);}
    let source=fx_sample(input_tex,u.input,p,false);
    let shape=source.a;
    var c=settle(back);
    var below=c;
    for(var i=0u;i<u.count;i++) {
        // The layer off its shape, the stroke away from the outline.
        let kind=u.ops[i].kind;
        let off=(kind==9u && shape<=0.) || (kind==8u && near.z<=0.5);
        if off && !stencil(u.ops[i].mode) {continue;}
        let op=u.ops[i];
        var ink: Ink;
        var inside=false;
        switch op.kind {
            case 5u, 6u, 7u: {ink=coat_ink(op,p,shape);inside=true;}
            case 8u: {ink=stroke_ink(op,shape,near);}
            // The layer itself, at its fill opacity.
            case 9u: {
                let fill=source*op.options.x;
                ink=Ink(fx_unpremult(fill).rgb,fill.a,op.mode);
            }
            // Its interior styles blend with the layer alone, then as one.
            case 10u: {below=c;c=settle(source*op.options.x);continue;}
            case 11u: {ink=Ink(fx_unpremult(c).rgb,c.a,op.mode);c=below;}
            default: {
                ink=edge_ink(op,p,shape,near);
                inside=op.kind==1u || op.kind==3u || (op.kind==4u && op.options.y==2.);
            }
        }
        if ink.alpha<=0. && !stencil(ink.mode) {continue;}
        c=settle(lay(c,ink,inside,p));
    }
    if has(MIX) {return finish(c,back,source,p);}
    return c;
}

// The outline's crossing nearest to a texel, relative to it.
fn seed(at: vec2u, side: u32) -> vec2f {
    let i=(at.y+1u)*side+at.x+1u;
    let shape=alphas[i];
    let n=vec4f(alphas[i+1u],alphas[i-1u],alphas[i+side],alphas[i-side]);
    let crossing=min(min(n.x,n.y),min(n.z,n.w))<0.5 && max(max(n.x,n.y),max(n.z,n.w))>=0.5;
    if !((shape>0. && shape<1.) || crossing || (shape>=0.5 && any(n<vec4f(0.5)))) {return vec2f(NOWHERE);}
    var nearest=vec2f(0);
    var best=1e6;
    let offsets=array<vec2f,4>(vec2f(1,0),vec2f(-1,0),vec2f(0,1),vec2f(0,-1));
    for(var k=0u;k<4u;k++) {
        if (n[k]>=0.5)!=(shape>=0.5) {
            let t=(0.5-shape)/(n[k]-shape);
            if t<best {best=t;nearest=offsets[k]*t;}
        }
    }
    if best==1e6 {
        let gradient=vec2f(n.x-n.y,n.z-n.w)*0.5;
        nearest=normalize(gradient+vec2f(1e-8))*clamp(0.5-shape,-0.5,0.5);
    }
    return nearest;
}

@compute @workgroup_size(16,16)
fn main(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_id) local: vec3u,
        @builtin(local_invocation_index) lane: u32) {
    let corner=u.roi.xy+vec2i(group.xy*SIDE);
    let reach=min(u.reach,REACH);
    let grid=SIDE+2u*reach;
    let outer=grid+2u;
    if lane==0u {atomicStore(&seen,0u);}
    workgroupBarrier();
    if reach>0u {
        var found=0u;
        for(var i=lane;i<outer*outer;i+=LANES) {
            let at=corner+vec2i(vec2u(i%outer,i/outer))-i32(reach)-1;
            let a=fx_sample(input_tex,u.input,vec2f(at)+0.5,false).a;
            alphas[i]=a;
            found|=select(0u,1u,a>0.)|select(0u,2u,a<1.);
        }
        atomicOr(&seen,found);
    }
    workgroupBarrier();
    // All clear or all covered: no outline near.
    let outline=atomicLoad(&seen)==3u;
    if outline {
        for(var i=lane;i<grid*grid;i+=LANES) {
            seeds[i]=seed(vec2u(i%grid,i/grid),outer);
        }
    }
    workgroupBarrier();
    let xy=corner+vec2i(local.xy);
    if any(xy>=u.roi.zw) {return;}
    let p=vec2f(xy)+0.5;
    var near=vec3f(0);
    if outline {
        var best=1e8;
        for(var y=0u;y<=2u*reach;y++) { for(var x=0u;x<=2u*reach;x++) {
            let delta=vec2f(vec2u(x,y))-f32(reach)+seeds[(local.y+y)*grid+local.x+x];
            let d=dot(delta,delta);
            if d<best {best=d;near=vec3f(delta,1.);}
        }}
    }
    if has(HAS_FIELD) {near=fx_sample(field_tex,u.field,p,false).xyz;}
    textureStore(out_tex,xy-u.roi.xy,stack(p,near));
}
