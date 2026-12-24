// The three "Unbalance" colors set the sliders when they are picked
// (`bae_effects::picked_sliders`) and change nothing here, as in AE.

// What a region's sliders add. Only their differences count.
fn balance(sliders:vec3f)->vec3f {
    return (sliders-dot(sliders,vec3f(1.0/3.0)))*0.005;
}
// How much of the correction Pinning leaves at `part` of the way from black (or
// white) to the middle.
fn unpinned(part:f32)->f32 {
    let rest=1.0-saturate(part/max(params.pinning*0.02,1e-6));
    return 1.0-rest*rest*rest;
}
// What is added to a color whose channels have the mean `mean`.
fn correction(mean:f32)->vec3f {
    // (AE's plug-in reads it from a table of 768.)
    let x=floor(saturate(mean)*767.0+0.001)/767.0;
    let black=params.black_point*0.01;
    let white=params.white_point*0.01;
    let middle=(black+white)*0.5;
    let mid=balance(vec3f(params.red_midtones,params.green_midtones,params.blue_midtones));
    var end=balance(vec3f(params.red_shadows,params.green_shadows,params.blue_shadows));
    var t=smoothstep(black,middle,x);
    if x>middle {
        end=balance(vec3f(params.red_highlights,params.green_highlights,params.blue_highlights));
        t=1.0-smoothstep(middle,white,x);
    }
    let pinned=unpinned(x/middle)*unpinned((1.0-x)/(1.0-middle));
    return mix(end,mid,t)*pinned*(1.0-params.blend_w_original*0.01);
}
fn cc_color_neutralizer(c:vec4f,px:BaePixel)->vec4f {
    if params.view==1u {
        var rgb=bae_input_straight(c).rgb;
        // AE's plug-in counts in whole levels in 8 bits, and leaves the fraction
        // of the correction out.
        let eight=(frame.flags&(BAE_FRAME_FLOAT|BAE_FRAME_16_BPC))==0u;
        if eight { rgb=round(rgb*255.0)/255.0; }
        rgb+=correction(dot(rgb,vec3f(1.0/3.0)));
        if eight { rgb=floor(rgb*255.0+0.002)/255.0; }
        return bae_premultiply(vec4f(rgb,c.a));
    }
    // From the top, over the whole layer: black to white, that corrected, the
    // middle gray corrected as each, and a graph (of the corrected gray, or of
    // black to white).
    let size=vec2f(frame.layer_bounds.max-frame.layer_bounds.min);
    let at=vec2f(px.pos-frame.layer_bounds.min);
    let last=max(size.x-1.0,1.0);
    let x=at.x/last;
    let row=floor(at.y*6.0/size.y);
    let added=correction(x);
    if row<1.0 { return vec4f(vec3f(x),1.0); }
    if row<2.0 { return vec4f(x+added,1.0); }
    if row<3.0 { return vec4f(0.5+added,1.0); }
    let ramp=params.view==3u;
    let height=size.y*0.5-0.5;
    let steep=abs(correction(x+0.5/last)-correction(x-0.5/last))*height;
    let y=size.y-1.0-(select(0.5,x,ramp)+added)*height;
    return vec4f(1.0-abs(at.y-y)/(select(1.0,1.5,ramp)+0.4*steep),1.0);
}
