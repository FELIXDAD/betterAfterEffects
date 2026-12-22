// AE 26.2.1's Beam, measured at 16 bits on 45 set-ups: a capsule whose radius
// goes evenly from end to end. With 3D Perspective the ends' thicknesses are
// how near they are.
fn beam_end(s: f32) -> vec2f {
    let near = max(params.starting_thickness,1e-3);
    let far = max(params.ending_thickness,1e-3);
    if params.perspective_3d == 0u { return vec2f(s,mix(near,far,s)); }
    let q = near/far;
    let k = select(1.0/(2.0/q-1.0),2.0*q-1.0,q>=1.0);
    return vec2f(s*k/(1.0-s+s*k),1.0/((1.0-s)/near+s/far));
}

fn beam(input_color: vec4f, px: BaePixel) -> vec4f {
    let ab = params.ending_point-params.starting_point;
    // A point is the middle of its pixel.
    let pos = vec2f(px.pos)+0.5-bae_scale(0.5)-params.starting_point;
    let head = params.time*(1.0+params.length);
    let start = beam_end(saturate(head-params.length));
    let end = beam_end(saturate(head));
    let t = clamp(dot(pos,ab)/max(dot(ab,ab),1e-6),start.x,end.x);
    let along = (t-start.x)/max(end.x-start.x,1e-6);
    let radius = max(bae_scale(mix(start.y,end.y,along))*0.5,1e-3);
    let dist = length(pos-ab*t);
    // The edge fades over the diameter at Softness 1, over a pixel at 0.
    let fade = 2.0*radius*params.softness+(1.0-params.softness);
    let coverage = saturate(0.5-(dist-radius)/max(fade,1e-3));
    let col = mix(params.inside_color,params.outside_color,min(dist/radius,1.0));
    let beam_color = bae_premultiply(vec4f(col.rgb,coverage));
    return beam_color + select(vec4f(0),bae_premultiply(bae_input_straight(input_color))*(1.0-beam_color.a),params.composite_on_original!=0u);
}
