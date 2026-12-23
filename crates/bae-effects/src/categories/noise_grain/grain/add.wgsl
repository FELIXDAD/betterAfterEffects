fn blend_ids()->vec4u {return vec4u(57,54,55,56);}
fn invert_id()->u32 {return 58u;}
fn amount_id()->u32 {return 53u;}

fn grain_field(pos:vec2f,scale:f32,seed:u32)->f32 {
    let preset=u32(value(27));
    let stock_size=select(select(0.75,1.25,preset==5u),2.,preset==1u);
    return grain_lattice(pos/max(vec2f(0.01),scale*stock_size*vec2f(value(30),1.)),seed,value(130));
}

// Midtone RGB deviations relative to the default grain, measured on the AE ramp.
fn stock_intensity(preset:u32)->vec3f {
    switch preset {
        case 3u:{return vec3f(3.641,5.123,5.952);}
        case 4u:{return vec3f(4.137,2.055,4.352);}
        case 5u:{return vec3f(2.546,1.218,3.226);}
        case 6u:{return vec3f(2.096,2.974,4.584);}
        case 7u:{return vec3f(4.384,3.071,3.111);}
        case 8u:{return vec3f(2.972,3.081,5.471);}
        case 9u:{return vec3f(2.963,3.353,4.896);}
        case 10u:{return vec3f(4.800,3.747,7.634);}
        case 11u:{return vec3f(2.569,4.057,6.544);}
        case 12u:{return vec3f(4.865,5.531,7.205);}
        case 13u:{return vec3f(1.867,2.378,4.018);}
        case 14u:{return vec3f(4.556,4.681,7.116);}
        case 15u:{return vec3f(4.390,3.281,5.307);}
        default:{return vec3f(1.);}
    }
}

fn channel_grain(pos:vec2f,scale:f32,channel:u32)->f32 {
    let time=u.time*u.fps*value(39);
    let seed=u32(value(13))+channel*41u+bitcast<u32>(i32(floor(time)))*11u;
    let first=grain_field(pos,scale*value(7),seed);
    if !enabled(38) {return first;}
    return mix(first,grain_field(pos,scale*value(7),seed+11u),smoothstep(0.,1.,fract(time)));
}

fn evaluate(p:vec2f)->vec4f {
    let c=fx_sample(input_tex,u.images[0],p,true);
    let rgb=c.rgb;
    let view=u32(value(21));
    if view==2u {return gray(matte(p,rgb));}
    if view==1u {
        let edge=abs(p-u.values[22].xy)/u.scale-0.5*vec2f(value(23),value(24));
        let d=max(edge.x,edge.y);
        if d>=0. {return output(rgb,c.a);}
        if d>=-2. && enabled(28) {return u.values[29];}
    }
    let pos=p/u.scale;
    var grain=vec3f(channel_grain(pos,value(32),0u),channel_grain(pos,value(33),1u),channel_grain(pos,value(34),2u));
    grain=mix(vec3f(fx_luma(grain)),grain,select(value(6),0.,enabled(5)));
    let lum=fx_luma(rgb);
    let lows=saturate(1.-lum/max(0.0001,value(43)));
    let highs=saturate((lum-value(43))/max(0.0001,1.-value(43)));
    let shadows=vec3f(value(44),value(47),value(50))*value(40);
    let mids=vec3f(value(45),value(48),value(51))*value(41);
    let highlights=vec3f(value(46),value(49),value(52))*value(42);
    grain*=(lows*shadows+(1.-lows-highs)*mids+highs*highlights)*vec3f(value(2),value(3),value(4))
        *mix(vec3f(1.),u.values[10].rgb,value(11)*0.01)*(vec3f(0.032,0.029,0.033)*value(8))*stock_intensity(u32(value(27)));
    switch u32(value(14)) {
        case 1u:{grain*=sqrt(max(vec3f(0.01),4.*rgb*(1.-rgb)));}
        case 2u:{grain*=rgb;}
        case 4u:{grain*=1.-rgb;}
        case 5u:{grain*=2.*min(rgb,1.-rgb);}
        default:{}
    }
    return output(rgb+(1.-kept(p,rgb))*grain,c.a);
}
