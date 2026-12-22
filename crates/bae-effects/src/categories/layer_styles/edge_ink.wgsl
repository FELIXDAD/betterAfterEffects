// What a shadow, glow or bevel along a layer's outline lays on a pixel. The
// including shader gives `soft_alpha(slot, p)`, the blurred silhouette, and
// `ramp_at(slot, t)`, a gradient.
const NO_RAMP=3u;
struct Op {
    kind: u32,
    mode: u32,
    soft: u32,
    ramp: u32,
    color: vec4f,
    shadow: vec4f,
    geometry: vec4f,
    light: vec4f,
    options: vec4f,
    paint: vec4f,
}
// Straight colour and coverage, and the mode it blends in.
struct Ink { color: vec3f, alpha: f32, mode: u32 }

// `near`: the offset to the outline's nearest point, z whether there is one
// (read by the precise techniques only).
fn edge_ink(op: Op, p: vec2f, shape: f32, near: vec3f) -> Ink {
    let geometry=op.geometry;
    let light=op.light;
    let options=op.options;
    let paint=op.paint;
    let exact=options.z>1.;
    var color=op.color;
    var mode=op.mode;
    // Where the style shows: nothing is read elsewhere.
    var support=shape;
    switch op.kind {
        case 0u: {support=select(1.,1.-shape,paint.w!=0.);}
        case 2u: {support=1.-shape;}
        case 4u: {
            if options.y==1. {support=1.-shape;}
            if options.y>=3. {support=1.;}
        }
        default: {}
    }
    if support<=0. {return Ink(vec3f(0),0.,mode);}
    var coverage=soft_alpha(op.soft,p-geometry.xy);
    var signed_distance=0.;
    if exact {
        signed_distance=select(1e5,length(near.xy),near.z>0.5)*select(1.,-1.,shape>=0.5);
        if op.kind==2u || op.kind==3u {
            let falloff=saturate(1.-abs(signed_distance)/max(options.w,0.001));
            coverage=select(falloff,1.-falloff,op.kind==3u);
        }
    }
    switch op.kind {
        case 1u: {coverage=1.-coverage;}
        case 3u: {coverage=select(1.-coverage,coverage,geometry.w!=0.);}
        case 4u: {
            var gradient=vec2f(0);
            if exact {
                let normal=near.xy/max(length(near.xy),0.001)*select(1.,-1.,signed_distance<0.);
                let t=saturate(1.-abs(signed_distance)/max(options.w,.001));
                let weight=select(select(0.,1.,t>0.),t,options.z==3.);
                gradient=normal*weight/max(options.w,1.);
            } else {
                gradient=vec2f(soft_alpha(op.soft,p+vec2f(1,0))-soft_alpha(op.soft,p-vec2f(1,0)),
                               soft_alpha(op.soft,p+vec2f(0,1))-soft_alpha(op.soft,p-vec2f(0,1)));
            }
            var slope=dot(gradient,light.xy);
            if light.z!=0. {slope*=1.-2.*coverage;}
            if slope<0. {color=op.shadow;mode=u32(options.x);}
            coverage=abs(slope);
        }
        default: {}
    }
    var density=saturate(coverage*geometry.z);
    if paint.x!=0. || op.ramp!=NO_RAMP {
        let random=style_random(p,19273u);
        density=saturate(density+(random-0.5)*4.*density*(1.-density)*paint.x);
        if op.ramp!=NO_RAMP {
            let stop=ramp_at(op.ramp,density+(random-0.5)*paint.y);
            color=vec4f(stop.rgb,color.a*stop.a);
        }
    }
    return Ink(color.rgb,density*color.a*support,mode);
}

// `ink` laid on `base`. Within the layer (`inside`) it colours what is there and
// does not mix with what shows through it.
fn lay(base: vec4f, ink: Ink, inside: bool, p: vec2f) -> vec4f {
    var under=base;
    var amount=ink.alpha;
    if inside {under=vec4f(fx_unpremult(base).rgb,1.);amount=1.;}
    let laid=style_blend(under,ink.color,amount,ink.mode,p);
    if !inside {return laid;}
    let alpha=max(base.a,ink.alpha);
    return vec4f(mix(base.rgb,laid.rgb*alpha,ink.alpha/max(alpha,.00001)),alpha);
}
