// The matte of the Object Matte effect over its layer: feather, contrast and
// shift, the refined edges, decontamination and the Layer panel's views.
struct Control {
    current: FxImage, matte: FxImage,
    roi: vec4i,
    // Kind of `scores` (see `matte_at`), bake, invert.
    flags: vec4u,
    // Half width of the edge, its shift.
    tuning: vec4f,
    edge: vec4f, soften: vec4f, cleaning: vec4f,
    // Layer panel view: (mode 1 boundary / 2 overlay, X-ray, 0, 0) and the
    // boundary / overlay colour with the overlay's opacity.
    view: vec4f, view_color: vec4f,
}
@group(0) @binding(0) var<uniform> u: Control;
@group(0) @binding(1) var current: texture_2d<f32>;
@group(0) @binding(2) var scores: texture_2d<f32>;
@group(0) @binding(3) var output: texture_storage_2d<WORKING_FORMAT, write>;

// (signed confidence, refine coverage, confidence expected from the frame
// before).
fn matte_at(p: vec2f) -> vec3f {
    let c = fx_bilinear(scores,u.matte,p,true);
    // Mattes frozen before the channels hold the confidence in alpha.
    if u.flags.x == 0u { return vec3f(c.a-0.5,0.0,c.a); }
    // Those frozen before the outline's distance have no expectation of it.
    if u.flags.x == 2u { return vec3f(c.r-0.5,c.g,c.b); }
    return vec3f(mix(c.r,c.b,u.edge.z*0.65)-0.5,c.g,smoothstep(-u.tuning.x,u.tuning.x,c.b-0.5));
}
@compute @workgroup_size(8,8)
fn resolve(@builtin(global_invocation_id) id:vec3u) {
    let pixel=u.roi.xy+vec2i(id.xy);
    if any(pixel>=u.roi.zw){return;}
    let p=vec2f(pixel)+0.5;
    if u.flags.y!=0u {
        // To freeze it, the matte before any of this.
        textureStore(output,id.xy,vec4f(fx_bilinear(scores,u.matte,p,true).rgb,1.0));
        return;
    }
    let m=matte_at(p);
    let src=fx_sample(current,u.current,p,true);
    var a=smoothstep(-u.tuning.x,u.tuning.x,m.x+u.tuning.y);
    var color=src.rgb;
    let region=select(0.0,max(m.y,select(0.0,1.0,u.edge.x>0.0)),u.edge.y!=0.0);
    var cleaned=0.0;
    if region>0.0 {
        // Locate samples on opposite sides of the matte. The minimum and
        // maximum confidences choose local background and foreground models.
        var low=m.x; var high=m.x;
        var bg=color; var fg=color;
        var sum=0.0; var weight=0.0;
        let reach=max(2.0, max(u.edge.x,5.0)+u.soften.x+u.soften.y+u.cleaning.y*u.cleaning.z);
        for(var ring=1;ring<=3;ring++){
            let r=f32(ring)*reach/3.0;
            for(var k=0;k<8;k++){
                let angle=f32(k)*0.785398163;
                let q=p+r*vec2f(cos(angle),sin(angle));
                let v=matte_at(q).x;
                let c=fx_sample(current,u.current,q,true).rgb;
                if v<low {low=v;bg=c;}
                if v>high {high=v;fg=c;}
                let w=1.0/(1.0+distance(color,c)*8.0);
                sum+=w*smoothstep(-u.tuning.x,u.tuning.x,v+u.tuning.y);weight+=w;
            }
        }
        if low<0.0 && high>0.0 {
            let axis=fg-bg;
            let power=dot(axis,axis);
            let projected=clamp(dot(color-bg,axis)/max(power,0.00001),0.0,1.0);
            var edge_alpha=mix(a,projected,smoothstep(0.0001,0.01,power));
            edge_alpha=mix(edge_alpha,m.z,u.edge.w*0.65);
            edge_alpha=mix(edge_alpha,sum/max(weight,0.001),1.0-exp(-0.08*(u.soften.x+u.soften.y)));
            edge_alpha=clamp((edge_alpha-0.5)*(1.0+u.soften.z*5.0)+0.5+u.soften.w,0.0,1.0);
            a=mix(a,edge_alpha,region);
            let clean=region*u.cleaning.x*(1.0-a);
            let estimated=clamp((color-(1.0-a)*bg)/max(a,0.05),min(fg,color)-0.1,max(fg,color)+0.1);
            color=mix(color,estimated,clean);
            cleaned=clean;
        }
    }
    if u.cleaning.w>0.0 && u.cleaning.x>0.0 {textureStore(output,id.xy,vec4f(vec3f(cleaned),1.0));return;}
    if u.flags.z!=0u {a=1.0-a;}
    let mode=u32(u.view.x+0.5);
    if mode!=0u || u.view.y!=0.0 {
        // The whole layer stays visible; the matte is drawn over it.
        var rgb=src.rgb;
        if mode==2u { rgb=mix(rgb,u.view_color.rgb,u.view_color.a*(1.0-a)); }
        if mode==1u {
            // The outline: neighbours on both sides of the matte's half level.
            var lo=a; var hi=a;
            for(var k=0;k<4;k++){
                let d=select(vec2f(0.0,1.5),vec2f(1.5,0.0),k<2)*select(-1.0,1.0,k%2==0);
                var v=smoothstep(-u.tuning.x,u.tuning.x,matte_at(p+d).x+u.tuning.y);
                if u.flags.z!=0u {v=1.0-v;}
                lo=min(lo,v); hi=max(hi,v);
            }
            if lo<0.5 && hi>=0.5 { rgb=mix(rgb,u.view_color.rgb,u.view_color.a); }
        }
        if u.view.y!=0.0 && region>0.0 { rgb=mix(rgb,vec3f(a),region); }
        textureStore(output,id.xy,vec4f(rgb*src.a,src.a));
        return;
    }
    textureStore(output,id.xy,vec4f(color*src.a*a,src.a*a));
}
