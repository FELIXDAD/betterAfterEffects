fn cc_threshold(c:vec4f,px:BaePixel)->vec4f {
    let rgb=bae_unpremultiply(c).rgb;
    // (Its own weights, as AE 26 draws it.)
    var signal=vec3f(dot(rgb,vec3f(0.304,0.53,0.166)));
    switch params.channel {
        case 2u:{signal=rgb;}
        case 3u:{let high=max(rgb.r,max(rgb.g,rgb.b));signal=vec3f(high-min(rgb.r,min(rgb.g,rgb.b)));}
        case 4u:{signal=vec3f(c.a);}
        default:{}
    }
    var bits=vec3f(over(signal.r),over(signal.g),over(signal.b));
    if params.invert!=0u{bits=1.-bits;}
    let out=select(vec4f(bits*c.a,c.a),vec4f(rgb*bits.x,bits.x),params.channel==4u);
    return mix(out,c,params.blend_w_original);
}
// What is on the level is over it. 8-bit values are the nearest whole ones; the level
// has 16 bits after the point.
fn over(value:f32)->f32 {
    let level=round(params.threshold*65536.)/65536.;
    if (frame.flags&BAE_FRAME_FLOAT)==0u {return f32(round(value*255.)>=level*255.);}
    return f32(value>=level);
}
