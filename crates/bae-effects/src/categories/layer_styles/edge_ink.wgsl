// What a shadow, glow or bevel of the Photoshop effects lays on a pixel. The
// including shader gives `soft_alpha(p)`, the blurred silhouette.
fn edge_ink(op: Op, p: vec2f, shape: f32) -> Ink {
    let geometry=op.geometry;
    let light=op.light;
    var color=op.color;
    var mode=op.mode;
    // Where the style shows: nothing is read elsewhere.
    var support=shape;
    switch op.kind {
        case 0u: {support=select(1.,1.-shape,op.paint.w!=0.);}
        case 2u: {support=1.-shape;}
        default: {}
    }
    if support<=0. {return Ink(vec3f(0),0.,mode);}
    var coverage=soft_alpha(p-geometry.xy);
    switch op.kind {
        case 1u: {coverage=1.-coverage;}
        case 3u: {coverage=select(1.-coverage,coverage,geometry.w!=0.);}
        case 4u: {
            let gradient=vec2f(soft_alpha(p+vec2f(1,0))-soft_alpha(p-vec2f(1,0)),
                               soft_alpha(p+vec2f(0,1))-soft_alpha(p-vec2f(0,1)));
            var slope=dot(gradient,light.xy);
            if light.z!=0. {slope*=1.-2.*coverage;}
            if slope<0. {color=op.shadow;mode=u32(op.options.x);}
            coverage=abs(slope);
        }
        default: {}
    }
    return Ink(color.rgb,saturate(coverage*geometry.z)*color.a*support,mode);
}
