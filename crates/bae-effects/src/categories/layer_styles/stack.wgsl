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
    // What AE's distances are measured to: any coverage, more than half.
    offsets: array<FxImage,2>,
}
const HAS_BACK=1u;
const HAS_MATTE=2u;
const HAS_FIELD=4u;
const MIX=8u;
const KEEP_ALPHA=16u;
const CROP=32u;
const LIGHT_SHADOW=64u;
const LIGHT_COLOR=128u;
// What `searching` draws with.
const ALL=0u;
const FEW=1u;
const LIGHT=2u;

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
@group(0) @binding(14) var ramp_3: texture_2d<f32>;
@group(0) @binding(15) var tile: texture_2d<f32>;
@group(0) @binding(16) var offsets_0: texture_2d<f32>;
@group(0) @binding(17) var offsets_1: texture_2d<f32>;
@group(0) @binding(18) var corners: texture_2d<f32>;
@group(0) @binding(19) var out_tex: texture_storage_2d<WORKING_FORMAT, write>;

const SIDE=16u;
const REACH=8u;
const LANES=256u;
const NOWHERE=1e5;
var<workgroup> alphas: array<f32,1156>; // SIDE + 2 * REACH + 2, squared
var<workgroup> seeds: array<vec2f,1024>; // SIDE + 2 * REACH, squared
var<workgroup> seen: atomic<u32>;
// Of every row of `seeds` (at most 32 wide) which texels are on the outline.
var<workgroup> marks: array<atomic<u32>,32>;
var<workgroup> rows: array<u32,32>;

fn bae_unpremultiply(c: vec4f) -> vec4f { return fx_unpremult(c); }
fn has(flag: u32) -> bool { return (u.flags & flag)!=0u; }
fn extended() -> bool { return u.float_depth!=0u; }
fn settle(c: vec4f) -> vec4f {
    if u.float_depth!=0u {return c;}
    let alpha=clamp(c.a,0.,1.);
    return vec4f(clamp(c.rgb,vec3f(0),vec3f(alpha)),alpha);
}

fn alpha_at(p: vec2f) -> f32 {return fx_sample(input_tex,u.input,p,false).a;}
fn offsets_at(p: vec2f, half: bool) -> vec4f {
    if half {return fx_sample(offsets_1,u.offsets[1],p,false);}
    return fx_sample(offsets_0,u.offsets[0],p,false);
}
fn soft_at(slot: u32, p: vec2f) -> vec4f {
    switch slot {
        case 0u: {return style_soft(soft_0,u.soft[0],p);}
        case 1u: {return style_soft(soft_1,u.soft[1],p);}
        case 2u: {return style_soft(soft_2,u.soft[2],p);}
        case 3u: {return style_soft(soft_3,u.soft[3],p);}
        case 4u: {return style_soft(soft_4,u.soft[4],p);}
        default: {return style_soft(soft_5,u.soft[5],p);}
    }
}
fn soft_alpha(slot: u32, p: vec2f) -> f32 {return soft_at(slot,p).a;}
fn ramp_at(slot: u32, t: f32) -> vec4f {
    switch slot {
        case 0u: {return style_gradient(t,ramp_0);}
        case 1u: {return style_gradient(t,ramp_1);}
        case 2u: {return style_gradient(t,ramp_2);}
        default: {return style_gradient(t,ramp_3);}
    }
}

// The colour of an overlay's or a stroke's gradient on a pixel.
fn gradient_at(op: Op, p: vec2f) -> vec4f {
    // What it spans: the layer as far as it is there, or `color` (corner, size);
    // and the stroke around it.
    var low=op.color.xy;
    var size=op.color.zw;
    if op.paint.x!=0. {
        let first=corner(textureLoad(corners,vec2i(0,0),0));
        let last=corner(textureLoad(corners,vec2i(0,1),0));
        if all(last>=first) {low=first;size=last+1.-first;}
    }
    let around=op.shadow.w;
    low-=around;
    size+=2.*around;
    // The colours end where a line at the angle through the middle leaves that;
    // from there they run back. The offset is a part of it.
    let axis=op.light;
    let across=size/max(abs(axis.xy),vec2f(1e-6));
    // AE takes a pixel's corner.
    let v=(p-0.5-low-size*(0.5+op.shadow.xy))/max(min(across.x,across.y)*op.shadow.z,0.001);
    let t=dot(v,axis.xy);
    var f=0.5+t;
    switch u32(axis.w) {
        case 2u: {f=length(v)*2.;}
        case 3u: {f=fract(atan2(v.y,v.x)/6.2831853-atan2(axis.y,axis.x)/6.2831853+1.);}
        case 4u: {f=abs(t)*2.;}
        case 5u: {f=2.*(abs(t)+abs(dot(v,vec2f(-axis.y,axis.x))));}
        default: {}
    }
    if axis.z==0. {f=1.-f;}
    return ramp_at(op.ramp,f);
}

// Pattern Overlay's tile on a pixel: AE takes the pixel's corner, and there what is
// on the way from one texel to the next.
fn tile_at(op: Op, p: vec2f) -> vec4f {
    let d=(p-0.5-op.geometry.xy)*op.geometry.z;
    let turn=op.light.xy;
    let size=op.light.zw;
    var q=vec2f(turn.x*d.x-turn.y*d.y,turn.y*d.x+turn.x*d.y);
    q-=floor(q/size)*size;
    let whole=vec2i(size);
    let a=min(vec2i(q),whole-1);
    let b=(a+1)%whole;
    let t=q-vec2f(a);
    return fx_unpremult(mix(
        mix(textureLoad(tile,a,0),textureLoad(tile,vec2i(b.x,a.y),0),t.x),
        mix(textureLoad(tile,vec2i(a.x,b.y),0),textureLoad(tile,b,0),t.x),t.y));
}

// Colour, gradient, satin and pattern overlays (kinds 5, 6, 7 and 12).
fn coat_ink(op: Op, p: vec2f, few: bool) -> Ink {
    var color=op.color;
    var coverage=1.;
    if !few && op.kind==6u {color=gradient_at(op,p);}
    if !few && op.kind==12u {color=tile_at(op,p);}
    if op.kind==7u {
        let d=op.geometry.xy;
        let satin=abs(soft_alpha(op.soft,p+d)-soft_alpha(op.soft,p-d));
        coverage=select(satin,1.-satin,op.geometry.z!=0.);
    }
    return Ink(color.rgb,saturate(coverage*op.options.x*color.a),op.mode);
}

// How much of a stroke `size` wide is on a pixel, outside (`position` 1),
// inside or on both sides of the outline.
fn stroke_coverage(size: f32, position: f32, shape: f32, near: vec3f) -> f32 {
    let distance=select(1e6,steps(near.xy),near.z>0.5)*select(1.,-1.,shape>=0.5);
    var range=vec2f(0,size);
    if position==2. {range=vec2f(-size,0);}
    if position==3. {range=vec2f(-size,size)*0.5;}
    return saturate(distance-range.x+0.5)*saturate(range.y-distance+0.5);
}
fn stroke_ink(op: Op, p: vec2f, shape: f32, near: vec3f, few: bool) -> Ink {
    let coverage=stroke_coverage(op.geometry.x,op.geometry.y,shape,near);
    var color=op.color;
    if !few && op.ramp!=NO_RAMP && coverage>0. {color=gradient_at(op,p);}
    return Ink(color.rgb,coverage*op.options.x*color.a,op.mode);
}

// Noise and a glow's gradient show in full from this much of it on.
const FULL=0.12;

// Whether a style is of the layer's inside: it covers all of it, and shows as
// far as the layer does.
fn interior(op: Op) -> bool {
    switch op.kind {
        case 1u, 3u, 5u, 6u, 7u, 12u: {return true;}
        case 4u: {return op.options.y==2.;}
        default: {return false;}
    }
}

// A shadow, glow or bevel (kinds 0 to 4) on a pixel.
fn outline_ink(op: Op, p: vec2f, shape: f32, near: vec3f, few: bool) -> Ink {
    let options=op.options;
    let paint=op.paint;
    // Where the style shows: nothing is read elsewhere.
    var support=1.;
    switch op.kind {
        case 0u: {support=select(1.,1.-shape,paint.w!=0.);}
        case 2u: {support=1.-shape;}
        case 4u: {
            switch u32(options.y) {
                case 1u: {support=1.-shape;}
                case 5u: {if !few {support=stroke_coverage(op.geometry.x,op.geometry.y,shape,near);}}
                default: {}
            }
        }
        default: {}
    }
    if support<=0. {return Ink(vec3f(0),0.,op.mode);}
    if op.kind==4u {
        let level=op.geometry.z;
        // Pillow Emboss falls on both sides of the outline.
        let away=options.y==4. && shape<0.5;
        var light: f32;
        if op.geometry.w!=0. {
            let lit=soft_at(op.soft,p);
            light=select(lit.a,lit.r,away);
        } else {
            var steep: vec2f;
            if few {steep=slope(op,p,1u);} else {steep=slope(op,p,u32(op.options.z));}
            light=facing(op,steep,select(1.,-1.,away));
        }
        if light>=level {
            let alpha=select(0.,(light-level)/(1.-level),level<1.);
            return Ink(op.color.rgb,saturate(alpha)*op.color.a*support,op.mode);
        }
        return Ink(op.shadow.rgb,saturate((level-light)/level)*op.shadow.a*support,u32(options.x));
    }
    var coverage: f32;
    let outside=op.kind==0u || op.kind==2u;
    if !few && options.z==2. {
        let d=distances(p,false);
        coverage=saturate((options.w+1.-select(d.y,d.x,outside))/(2.*(paint.z+1.)));
    } else {
        coverage=soft_alpha(op.soft,p-op.geometry.xy);
        if !outside {coverage=1.-coverage;}
    }
    var density=saturate(coverage*op.geometry.z);
    if op.kind==3u && op.geometry.w!=0. {density=1.-density;}
    var color=op.color;
    var alpha=density;
    if !few && (paint.x!=0. || op.ramp!=NO_RAMP) {
        let random=2.*style_random(p,19273u)-1.;
        let full=saturate(coverage/FULL);
        density=saturate(density+random*paint.x);
        alpha=min(density,full);
        if op.ramp!=NO_RAMP {
            let stop=ramp_at(op.ramp,density+random*paint.y);
            color=vec4f(stop.rgb,color.a*stop.a);
            // The colours show the glow's strength; an inner glow is all over
            // the layer.
            alpha=select(1.,full,op.kind==2u);
        }
    }
    return Ink(color.rgb,alpha*color.a*support,op.mode);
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
    if has(KEEP_ALPHA) {merged=vec4f(fx_unpremult(merged).rgb*back.a,back.a);}
    // A channel that is off stays as it is below; all off: the transparency too.
    let some=any(u.channels.rgb>vec3f(0));
    return settle(vec4f(mix(back.rgb,merged.rgb,u.channels.rgb),select(back.a,merged.a,some)));
}

// `few` is a constant wherever this is called: the program for only what most
// styles need (`Steps::few`) leaves out the rest, and a GPU runs more of it side
// by side.
fn stack(p: vec2f, near: vec3f, few: bool) -> vec4f {
    var back=vec4f(0);
    if has(HAS_BACK) {back=fx_sample(back_tex,u.back,p,false);}
    if has(CROP) && (any(p<u.work.xy) || any(p>=u.work.zw)) {return settle(back);}
    let source=fx_sample(input_tex,u.input,p,false);
    let shape=source.a;
    var c=settle(back);
    // The layer and its interior styles as if it covered the pixel; then as
    // much of that over what was there as the layer does cover.
    var below=c;
    var within=false;
    for(var i=0u;i<u.count;i++) {
        // Off the layer and away from the outline: nothing to draw, nor to read.
        let kind=u.ops[i].kind;
        if ((kind==9u || kind==10u) && shape<=0.) || (kind==8u && near.z<=0.5) {continue;}
        let op=u.ops[i];
        var base=c;
        var ink=Ink(vec3f(0),0.,op.mode);
        if op.kind==9u || op.kind==10u {
            if shape>0. {
                below=c;
                within=true;
                let color=fx_unpremult(source).rgb;
                // Its interior styles blend with the layer alone, then as one.
                if op.kind==10u {c=vec4f(color,1.);}
                else {ink=Ink(color,op.options.x,op.mode);}
            }
        } else if op.kind==11u {
            if within {
                base=below;
                ink=Ink(c.rgb,op.options.x,op.mode);
                c=below;
            }
        } else {
            let inside=interior(op);
            if within && !inside {
                c=mix(below,c,shape);
                base=c;
                within=false;
            }
            // Not off the layer, nor away from the outline.
            if select(op.kind!=8u || near.z>0.5,within,inside) {
                switch op.kind {
                    case 5u, 6u, 7u, 12u: {ink=coat_ink(op,p,few);}
                    case 8u: {ink=stroke_ink(op,p,shape,near,few);}
                    default: {ink=outline_ink(op,p,shape,near,few);}
                }
            }
        }
        if ink.alpha>0. {c=settle(laid(base,ink,p,few));}
    }
    if within {c=mix(below,c,shape);}
    if has(MIX) {
        if few {return settle(mix(back,c,u.opacity));}
        return finish(c,back,source,p);
    }
    return c;
}
fn laid(base: vec4f, ink: Ink, p: vec2f, few: bool) -> vec4f {
    if few {return style_blend_few(base,ink.color,ink.alpha,ink.mode);}
    return style_blend(base,ink.color,ink.alpha,ink.mode,p);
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

fn near_in_field(p: vec2f) -> vec3f {
    let v=fx_sample(field_tex,u.field,p,false);
    return vec3f(found(v),select(0.,1.,v.x>0.));
}

fn searching(group: vec2u, local: vec2u, lane: u32, program: u32) {
    let corner=u.roi.xy+vec2i(group*SIDE);
    let reach=min(u.reach,REACH);
    let grid=SIDE+2u*reach;
    let outer=grid+2u;
    if lane==0u {atomicStore(&seen,0u);}
    if lane<32u {atomicStore(&marks[lane],0u);}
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
            let at=vec2u(i%grid,i/grid);
            let s=seed(at,outer);
            seeds[i]=s;
            if s.x<NOWHERE*0.5 {atomicOr(&marks[at.y],1u<<at.x);}
        }
    }
    workgroupBarrier();
    if lane<32u {rows[lane]=atomicLoad(&marks[lane]);}
    workgroupBarrier();
    let xy=corner+vec2i(local);
    if any(xy>=u.roi.zw) {return;}
    let p=vec2f(xy)+0.5;
    var near=vec3f(0);
    if outline {
        // Only what is on the outline, row by row: nearly all of the square is not.
        var best=1e8;
        let across=(2u<<(2u*reach))-1u;
        for(var y=0u;y<=2u*reach;y++) {
            var row=(rows[local.y+y]>>local.x)&across;
            while row!=0u {
                let x=firstTrailingBit(row);
                row&=row-1u;
                let delta=vec2f(vec2u(x,y))-f32(reach)+seeds[(local.y+y)*grid+local.x+x];
                let d=steps(delta);
                if d<best {best=d;near=vec3f(delta,1.);}
            }
        }
    }
    if has(HAS_FIELD) {near=near_in_field(p);}
    var c: vec4f;
    if program==LIGHT {c=light_stack(p,near,true);} else {c=stack(p,near,program==FEW);}
    textureStore(out_tex,xy-u.roi.xy,c);
}
@compute @workgroup_size(16,16)
fn main(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_id) local: vec3u,
        @builtin(local_invocation_index) lane: u32) {
    searching(group.xy,local.xy,lane,ALL);
}
@compute @workgroup_size(16,16)
fn main_few(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_id) local: vec3u,
            @builtin(local_invocation_index) lane: u32) {
    searching(group.xy,local.xy,lane,FEW);
}
@compute @workgroup_size(16,16)
fn light_stroke(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_id) local: vec3u,
                @builtin(local_invocation_index) lane: u32) {
    searching(group.xy,local.xy,lane,LIGHT);
}

// `stack` for what most layers have: a soft shadow under the layer (`LIGHT_SHADOW`),
// a colour over it (`LIGHT_COLOR`) and a `stroke`, at any opacity. Straight on: of
// a program without the loop and what only other styles need, a GPU runs more
// side by side.
fn light_stack(p: vec2f, near: vec3f, stroke: bool) -> vec4f {
    var back=vec4f(0);
    if has(HAS_BACK) {back=fx_sample(back_tex,u.back,p,false);}
    if has(CROP) && (any(p<u.work.xy) || any(p>=u.work.zw)) {return settle(back);}
    let source=fx_sample(input_tex,u.input,p,false);
    let shape=source.a;
    var c=settle(back);
    var i=0u;
    if has(LIGHT_SHADOW) {
        let support=select(1.,1.-shape,u.ops[0].paint.w!=0.);
        if support>0. {
            let density=saturate(soft_alpha(0u,p-u.ops[0].geometry.xy)*u.ops[0].geometry.z);
            c=lay(c,Ink(u.ops[0].color.rgb,density*u.ops[0].color.a*support,u.ops[0].mode),p);
        }
        i=1u;
    }
    if shape>0. {
        var top=lay(c,Ink(fx_unpremult(source).rgb,u.ops[i].options.x,u.ops[i].mode),p);
        if has(LIGHT_COLOR) {
            let coverage=saturate(u.ops[i+1u].options.x*u.ops[i+1u].color.a);
            top=lay(top,Ink(u.ops[i+1u].color.rgb,coverage,u.ops[i+1u].mode),p);
        }
        c=mix(c,top,shape);
    }
    if stroke && near.z>0.5 {
        let k=i+select(1u,2u,has(LIGHT_COLOR));
        let coverage=stroke_coverage(u.ops[k].geometry.x,u.ops[k].geometry.y,shape,near);
        c=lay(c,Ink(u.ops[k].color.rgb,coverage*u.ops[k].options.x*u.ops[k].color.a,u.ops[k].mode),p);
    }
    if has(MIX) {c=settle(mix(back,c,u.opacity));}
    return c;
}
fn lay(base: vec4f, ink: Ink, p: vec2f) -> vec4f {
    if ink.alpha<=0. {return base;}
    return settle(style_blend(base,ink.color,ink.alpha,ink.mode,p));
}

@compute @workgroup_size(16,16)
fn light(@builtin(global_invocation_id) id: vec3u) {
    let xy=u.roi.xy+vec2i(id.xy);
    if any(xy>=u.roi.zw) {return;}
    textureStore(out_tex,xy-u.roi.xy,light_stack(vec2f(xy)+0.5,vec3f(0),false));
}

// `main` where no step looks for the outline here: without the memory for that,
// which leaves a GPU core room for few of these groups at a time.
fn ready(id: vec2u, few: bool) {
    let xy=u.roi.xy+vec2i(id);
    if any(xy>=u.roi.zw) {return;}
    let p=vec2f(xy)+0.5;
    var near=vec3f(0);
    if has(HAS_FIELD) {near=near_in_field(p);}
    textureStore(out_tex,xy-u.roi.xy,stack(p,near,few));
}
@compute @workgroup_size(16,16)
fn plain(@builtin(global_invocation_id) id: vec3u) {ready(id.xy,false);}
@compute @workgroup_size(16,16)
fn plain_few(@builtin(global_invocation_id) id: vec3u) {ready(id.xy,true);}
