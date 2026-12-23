// As CC Cross Blur's plug-in (AE 26.2.1): the picture blurred across, or as it is at a
// Radius X of 0, and the same down. Blend is the mean of the two; in the other modes one
// lies over the other.
fn evaluate(p:vec2f)->vec4f {
    let a=fx_bilinear(map_a,u.images[1],p,false);let b=fx_bilinear(map_b,u.images[2],p,false);
    let mode=u32(value(3));
    if mode==1u {return 0.5*(a+b);}
    // Where only one is; Add takes all of both.
    var rgb=a.rgb*(1.-b.a)+b.rgb*(1.-a.a);
    switch mode {
        case 2u:{rgb=a.rgb+b.rgb;}
        case 3u:{rgb=a.rgb+b.rgb-a.rgb*b.rgb;}
        case 4u:{rgb+=a.rgb*b.rgb;}
        case 5u:{rgb+=max(a.rgb*b.a,b.rgb*a.a);}
        default:{rgb+=min(a.rgb*b.a,b.rgb*a.a);}
    }
    return fx_stored(vec4f(rgb,a.a+b.a-a.a*b.a),u32(u.store==1u));
}
