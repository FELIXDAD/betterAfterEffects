// Styles blend as Photoshop does, also in AE (26.2.1, measured mode by mode).
// Modes from FILL on are its eight "special" ones, where the opacity scales the
// ink before it blends; most others share the generated-colour kernel. The
// including shader gives `extended()`: whether colours may be past white.
const FILL=100u;
const LUMA=vec3f(.3,.59,.11);
fn style_random(p:vec2f, seed:u32)->f32 {
    let pixel=bitcast<vec2u>(vec2i(floor(p)));
    var h=seed ^ (pixel.x*0x9e3779b9u) ^ (pixel.y*0x85ebca6bu);
    h=(h^(h>>16u))*0x7feb352du;
    h=(h^(h>>15u))*0x846ca68bu;
    return f32((h^(h>>16u))>>8u)/16777216.;
}
// `s` blended on `b`, straight colours; the opacity `a` only for those from
// FILL on.
fn overlap(b:vec3f,s:vec3f,a:f32,mode:u32)->vec3f {
    let one=vec3f(1);
    let none=vec3f(1e-6);
    var v: vec3f;
    switch mode {
        case 33u: {v=select(b,s,dot(s,LUMA)<dot(b,LUMA));}
        case 34u: {v=select(b,s,dot(s,LUMA)>dot(b,LUMA));}
        case 35u: {v=b-s;}
        case 36u: {v=select(vec3f(0),b/max(s,none),b>vec3f(0));}
        // Colour Burn, Linear Burn, Colour Dodge, Linear Dodge.
        case 101u: {v=select(one-(one-b)/max(one-a+a*s,none),one,b>=one);}
        case 102u: {v=b+a*s-a;}
        case 103u: {v=select(b/max(one-a*s,none),vec3f(0),b<=vec3f(0));}
        case 104u: {v=b+a*s;}
        // Vivid Light, Linear Light, Hard Mix, Difference.
        case 105u: {
            let burnt=select(one-(one-b)/max(one-a+2.*a*s,none),one,b>=one);
            let dodged=select(b/max(one-a*(2.*s-one),none),vec3f(0),b<=vec3f(0));
            v=select(dodged,burnt,s<=vec3f(.5));
        }
        case 106u: {v=b+a*(2.*s-one);}
        case 107u: {v=saturate(select((b+a*s-a)/max(1.-a,1e-6),step(one,b+s),a>=1.));}
        case 108u: {v=abs(b-a*s);}
        default: {v=generated_blend(vec4f(b,1),s,1.,mode).rgb;}
    }
    v=max(v,vec3f(0));
    return select(min(v,one),v,extended());
}
// Ink of a straight `color` laid on `base`, `alpha` of it.
fn style_blend(base:vec4f,color:vec3f,alpha:f32,mode:u32,p:vec2f)->vec4f {
    let a=saturate(alpha);
    if mode==31u || mode==32u {
        let seed=select(0u,u32(abs(u.time*u.fps)),mode==32u);
        return select(base,vec4f(color,1.),style_random(p,seed)<a);
    }
    let v=overlap(fx_unpremult(base).rgb,color,a,mode);
    let laid=select((1.-a)*base.rgb+a*base.a*v,base.a*v,mode>FILL);
    return vec4f(laid+a*(1.-base.a)*color,a+(1.-a)*base.a);
}
// `style_blend` in Normal, Multiply (5) or Screen (6): the same sums.
fn style_blend_few(base:vec4f,color:vec3f,alpha:f32,mode:u32)->vec4f {
    let a=saturate(alpha);
    let b=fx_unpremult(base).rgb;
    var v=color;
    if mode==5u {v=b*color;}
    if mode==6u {v=b+color-b*color;}
    v=max(v,vec3f(0));
    v=select(min(v,vec3f(1)),v,extended());
    return vec4f((1.-a)*base.rgb+a*base.a*v+a*(1.-base.a)*color,a+(1.-a)*base.a);
}

fn style_gradient(t:f32, ramp:texture_2d<f32>)->vec4f {
    let x=saturate(t)*1023.;
    let i=i32(x);
    return mix(textureLoad(ramp,vec2i(i,0),0),textureLoad(ramp,vec2i(min(i+1,1023),0),0),fract(x));
}
