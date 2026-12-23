fn cc_color_offset(c:vec4f, px:BaePixel)->vec4f {
    let rgb=bae_unpremultiply(c).rgb;
    let phase=vec3f(params.red_phase,params.green_phase,params.blue_phase)/360.;
    if all(phase==vec3f(0)) {return c;}
    let shifted=rgb+phase;
    var mapped=fract(shifted);
    // Whole turns leave a colour as it is.
    var still=phase==vec3f(0);
    if params.overflow==1u {still=fract(phase)==vec3f(0);}
    if params.overflow==2u {mapped=1.-abs(fract(shifted*0.5)*2.-1.);}
    // Polarize: a level is a height on a half circle, which the phase turns by its
    // half (AE 26.2.1's plug-in, 32 bpc).
    if params.overflow==3u {
        mapped=0.5-0.5*cos(acos(clamp(1.-2.*rgb,vec3f(-1),vec3f(1)))+phase*3.14159265);
    }
    return vec4f(select(mapped,rgb,still)*c.a,c.a);
}
