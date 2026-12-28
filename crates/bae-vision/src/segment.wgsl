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
    // Layer panel view: (mode 1 boundary / 2 overlay, X-ray), then how near the
    // outline the edge is refined without the brush (as in `scores`), 0, and the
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
// Within the refined edge nobody knows yet what is subject: a pixel's colour is a
// mixture of the subject's next to that region and of what is behind, by which it is
// seen through as far. Where the outline was drawn through it does not matter.
const RAYS=12;
struct Sides {
    subject: vec3f, alpha: f32,
    behind: vec3f, contrast: f32,
    known: bool,
}
fn sides(p:vec2f,color:vec3f)->Sides {
    let unsure=max(0.05,u.view.z);
    var fg: array<vec4f,RAYS>; var bg: array<vec4f,RAYS>;
    var near=vec2f(1e9);
    for(var k=0;k<RAYS;k++){
        let angle=(f32(k)+0.5)*0.5235988;
        let way=vec2f(cos(angle),sin(angle));
        // The colour, and how far it is; nothing found yet is 0 away.
        var f=vec4f(0.0); var b=vec4f(0.0);
        var r=2.0;
        for(var n=0;n<13;n++){
            let q=p+r*way;
            let there=(q-u.current.origin)*u.current.scale;
            if any(there<vec2f(0.0)) || any(there>=vec2f(u.current.size)) {break;}
            let v=matte_at(q);
            if v.y<0.05 && abs(v.x)>unsure && select(b.w,f.w,v.x>0.0)==0.0 {
                let c=vec4f(fx_sample(current,u.current,q,true).rgb,r);
                if v.x>0.0 {f=c;near.x=min(near.x,r);} else {b=c;near.y=min(near.y,r);}
            }
            if f.w>0.0 && b.w>0.0 {break;}
            r=r*1.4+0.6;
        }
        fg[k]=f; bg[k]=b;
    }
    var out=Sides(color,0.0,color,0.0,max(near.x,near.y)<1e9);
    if !out.known {return out;}
    var weight=0.0; var alpha=0.0; var contrast=0.0;
    var subject=vec3f(0.0); var behind=vec3f(0.0);
    for(var k=0;k<RAYS;k++){
        let f=fg[k];
        if f.w==0.0 {continue;}
        for(var l=0;l<RAYS;l++){
            let b=bg[l];
            if b.w==0.0 {continue;}
            let axis=f.rgb-b.rgb;
            let power=dot(axis,axis);
            let part=clamp(dot(color-b.rgb,axis)/max(power,1e-5),0.0,1.0);
            let off=color-mix(b.rgb,f.rgb,part);
            // The pairs that explain the colour, the near ones first.
            let w=exp(-400.0*dot(off,off)-0.35*min(f.w/near.x+b.w/near.y-2.0,80.0))*min(power*100.0,1.0)+1e-9;
            weight+=w; alpha+=w*part; contrast+=w*power;
            subject+=w*f.rgb; behind+=w*b.rgb;
        }
    }
    out.alpha=clamp((alpha/weight-0.05)/0.89,0.0,1.0);
    out.contrast=contrast/weight;
    out.subject=subject/weight; out.behind=behind/weight;
    return out;
}
// The matte around, by what looks alike.
fn averaged(p:vec2f,color:vec3f,soft:f32)->f32 {
    var sum=0.0; var weight=0.0;
    let reach=max(u.edge.x,5.0)+soft+u.cleaning.y*u.cleaning.z;
    for(var k=0;k<24;k++){
        let angle=f32(k)*0.785398163;
        let q=p+f32(k/8+1)*reach/3.0*vec2f(cos(angle),sin(angle));
        let w=1.0/(1.0+distance(color,fx_sample(current,u.current,q,true).rgb)*8.0);
        sum+=w*smoothstep(-u.tuning.x,u.tuning.x,matte_at(q).x+u.tuning.y);weight+=w;
    }
    return sum/max(weight,0.001);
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
        let found=sides(p,color);
        if found.known {
            var edge_alpha=mix(a,found.alpha,smoothstep(0.0001,0.01,found.contrast));
            edge_alpha=mix(edge_alpha,m.z,u.edge.w*0.65);
            let soft=u.soften.x+u.soften.y;
            if soft>0.0 {edge_alpha=mix(edge_alpha,averaged(p,color,soft),1.0-exp(-0.08*soft));}
            edge_alpha=clamp((edge_alpha-0.5)*(1.0+u.soften.z*5.0)+0.5+u.soften.w,0.0,1.0);
            a=mix(a,edge_alpha,region);
            let clean=region*u.cleaning.x*(1.0-a);
            let estimated=clamp((color-(1.0-a)*found.behind)/max(a,0.05),min(found.subject,color)-0.1,max(found.subject,color)+0.1);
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
