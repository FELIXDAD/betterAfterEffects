// The colour matching of Blend with Original (AE 26.2.1, the same in Add, Match
// and Remove Grain). `how`: colour mode (3 and up match), tolerance, softness,
// inverted; `eight`: the project has 8 bits.
fn intensity(c:vec3f,eight:bool)->f32 {
    let l=(c.r+c.g+c.b)/3.;
    return select(l,floor(l*255.+0.001)/255.,eight);
}
// How far two colours are apart, squared. Hue and chroma are approximations.
fn difference(rgb:vec3f,reference:vec3f,mode:u32,eight:bool)->f32 {
    let d=rgb-reference;
    switch mode {
        case 4u:{let h=2.*abs(fract(fx_hsl(rgb).x-fx_hsl(reference).x+0.5)-0.5);return h*h;}
        case 5u:{let s=fx_hsl(rgb).y-fx_hsl(reference).y;return s*s;}
        case 6u:{let l=intensity(rgb,eight)-(reference.r+reference.g+reference.b)/3.;return l*l;}
        case 7u,8u,9u:{return d[mode-7u]*d[mode-7u];}
        default:{return dot(d,d)/3.;}
    }
}
fn matching(rgb:vec3f,colour:vec3f,how:vec4f,eight:bool)->f32 {
    // AE hands the colour over in 8 bits, whatever the depth.
    let d=difference(rgb,floor(colour*255.+0.5)/255.,u32(how.x),eight);
    let m=1.-saturate((d-how.y*how.y)/max(how.z*how.z,1e-8));
    return select(m,1.-m,how.w!=0.);
}
