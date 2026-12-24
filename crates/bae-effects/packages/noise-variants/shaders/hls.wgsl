// The noise of Noise HLS and Noise HLS Auto as AE 26.2.1 draws it, measured
// by its mean, spread, distribution and grain: the points are other ones.

// One pixel's noise for hue, lightness and saturation: a straight line from
// one random number to the next, one a step, from a start of its own.
fn hls_white(cell:vec2i, phase:f32, squared:bool)->vec3f {
    let at=phase+noise_random(cell,0x40000001).x;
    let step=2*i32(floor(at));
    var a=2.*noise_random(cell,step)-1.;
    var b=2.*noise_random(cell,step+2)-1.;
    if squared {
        a*=2.*noise_random(cell,step+1)-1.;
        b*=2.*noise_random(cell,step+3)-1.;
    }
    return mix(a,b,fract(at));
}

// How much of the noise `away` pixels off goes into a grain of `size`.
fn hls_grain_weight(away:f32, size:f32)->f32 {
    if away==0. {return 1.;}
    if size>=3. {
        // Three boxes, one after the other.
        let x=away/(0.737*size+1.08);
        let tail=max(1.5-x,0.);
        return select(tail*tail/1.5,1.-x*x/0.75,x<0.5);
    }
    if away==1. {
        if size<0.5 {return 0.5566*size;}
        if size<1. {return mix(0.2783,0.506,2.*size-1.);}
        if size<2. {return mix(0.514,0.7414,size-1.)+0.09*(size-1.)*(2.-size);}
        return mix(0.7414,0.871,size-2.);
    }
    if away==2. {return select(mix(0.2789,0.5156,size-2.),0.2789*max(size-1.,0.),size<2.);}
    return select(0.,0.2*max(size-2.,0.),away==3.);
}

// How many pixels away a grain of `size` reaches.
fn hls_grain_reach(size:f32)->i32 {
    return select(i32(ceil(size)),i32(1.1055*size+1.62),size>=3.);
}

// The grain's size in pixels of the picture, at its own resolution.
fn hls_grain_size()->f32 {
    return params.grain_size*frame.downsample.x;
}

// The noise of each pixel, for the grain.
@compute @workgroup_size(8,8)
fn hls_field(@builtin(global_invocation_id) id:vec3u) {
    let p=bae_target_pixel(id);
    if !bae_in_target(p) {return;}
    bae_store(p,vec4f(hls_white(p,hls_phase(),false),1.));
}

// The grain is that noise smoothed across, then down. At the picture's edge,
// which a blur before it puts outside the layer, it is of the pixels inside.
@compute @workgroup_size(8,8)
fn hls_across(@builtin(global_invocation_id) id:vec3u) {
    let p=bae_target_pixel(id);
    if !bae_in_target(p) {return;}
    let size=hls_grain_size();
    let reach=hls_grain_reach(size);
    let low=max(-reach,bae_rect_field().min.x-p.x);
    let high=min(reach,bae_rect_field().max.x-1-p.x);
    var sum=vec4f(0.);
    for(var x=low;x<=high;x++){
        sum+=hls_grain_weight(f32(abs(x)),size)*vec4f(bae_load_field(p+vec2i(x,0)).rgb,1.);
    }
    bae_store(p,sum/max(sum.w,1e-6));
}

@compute @workgroup_size(8,8)
fn hls_grain(@builtin(global_invocation_id) id:vec3u) {
    let p=bae_target_pixel(id);
    if !bae_in_target(p) {return;}
    let size=hls_grain_size();
    let reach=hls_grain_reach(size);
    let low=max(-reach,bae_rect_across().min.y-p.y);
    let high=min(reach,bae_rect_across().max.y-1-p.y);
    var sum=vec4f(0.);
    for(var y=low;y<=high;y++){
        sum+=hls_grain_weight(f32(abs(y)),size)*vec4f(bae_load_across(p+vec2i(0,y)).rgb,1.);
    }
    let noise=sum.rgb*((1.+0.2*size)/max(sum.w,1e-6));
    bae_store(p,bae_depth_clamp(hls_with(bae_load_input(p),noise)));
}

@compute @workgroup_size(8,8)
fn hls_plain(@builtin(global_invocation_id) id:vec3u) {
    let p=bae_target_pixel(id);
    if !bae_in_target(p) {return;}
    let noise=hls_white(p,hls_phase(),params.noise==2u);
    bae_store(p,bae_depth_clamp(hls_with(bae_load_input(p),noise)));
}

// The colour with this much noise in its hue, lightness and saturation.
fn hls_with(c:vec4f, noise:vec3f)->vec4f {
    let src=bae_input_straight(c);
    // 100 is a whole turn of the hue.
    let added=noise*vec3f(params.hue,params.lightness,params.saturation)*0.01;
    let was=fx_hsl(src.rgb);
    let hsl=vec3f(fract(was.x+added.x),saturate(was.y+added.z),saturate(was.z+added.y));
    return bae_premultiply(vec4f(fx_rgb(hsl),src.a));
}
