// Accumulate spatial and colour likelihoods at the stroke's source time.
// A current-to-source flow field carries the seed and colour model together.
struct Segment { ends: vec4f, settings: vec4f }
struct Control {
    current: FxImage, base: FxImage, flow: FxImage,
    roi: vec4i, flags: vec4u, tuning: vec4f,
    edge: vec4f, soften: vec4f, cleaning: vec4f, options: vec4f,
    // Layer panel view: (mode 1 boundary / 2 overlay, X-ray, 0, 0) and the
    // boundary / overlay colour with the overlay's opacity.
    view: vec4f, view_color: vec4f,
    segments: array<Segment, 32>
}
@group(0) @binding(0) var<uniform> u: Control;
@group(0) @binding(1) var current: texture_2d<f32>;
@group(0) @binding(2) var base: texture_2d<f32>;
@group(0) @binding(3) var flow: texture_2d<f32>;
@group(0) @binding(4) var scores: texture_2d<f32>;
@group(0) @binding(5) var output: texture_storage_2d<WORKING_FORMAT, write>;

@compute @workgroup_size(8,8)
fn accumulate(@builtin(global_invocation_id) id: vec3u) {
    let pixel = u.roi.xy + vec2i(id.xy);
    if any(pixel >= u.roi.zw) { return; }
    let p = vec2f(pixel) + 0.5;
    var q = p;
    if u.flags.y != 0u { q += fx_bilinear(flow,u.flow,p,true).xy; }
    let rgb = fx_sample(current,u.current,p,true).rgb;
    var score = vec4f(0.0,0.34,0.0,0.0);
    if u.flags.z != 0u { score = textureLoad(scores,id.xy,0); }
    for (var i=0u; i<u.flags.x; i++) {
        let seed = u.segments[i];
        let v = seed.ends.zw - seed.ends.xy;
        let center = seed.ends.xy + v * clamp(dot(q-seed.ends.xy,v)/max(dot(v,v),0.001),0.0,1.0);
        let radius = abs(seed.settings.x);
        let distance_px = distance(center,q);
        if seed.settings.z != 0.0 {
            let coverage = 1.0-smoothstep(max(0.0,radius-1.0),radius+1.0,distance_px);
            // Alt subtracts from the refine region.
            score.z = select(max(score.z,coverage),min(score.z,1.0-coverage),seed.settings.x<0.0);
            continue;
        }
        // The selection brush is a hard constraint, never a colour sample.
        // Later marks win even after hundreds of segments (half precision).
        let manual = seed.settings.w == 1.0;
        if distance_px <= radius {
            if seed.settings.x > 0.0 {
                score.x = select(2.0, 3.0, manual);
                score.y = 0.34;
            } else {
                score.x = 0.0;
                score.y = 2.0;
            }
        }
        if manual {continue;}
        let sample_color = fx_sample(base,u.base,center,true).rgb;
        let halfway = fx_sample(base,u.base,mix(center,q,0.5),true).rgb;
        let reference = fx_sample(base,u.base,q,true).rgb;
        let temporal_error = distance(sample_color, reference);
        let color_error = mix(distance(sample_color,rgb),temporal_error,u.edge.z);
        let anchor_cost = (3.0*temporal_error + max(0.0,distance_px-radius)/(radius*5.0+u.tuning.x));
        let anchor = exp(-anchor_cost);
        // Signed likelihood in the motion-compensated reference frame.
        if seed.settings.x > 0.0 {
            let size = vec2f(u.roi.zw-u.roi.xy);
            let reach = max(radius*5.0+u.tuning.x, min(size.x,size.y)*0.65);
            let proximity = exp(-max(0.0,distance_px-radius)/reach);
            let broad = u.options.x > 1.0 && seed.settings.w == 0.0;
            score.w = max(score.w, select(anchor,proximity,broad));
        }
        let barrier = max(distance(sample_color,halfway),distance(halfway,rgb));
        let cost = (color_error * 3.0 + barrier * u.tuning.y)
             + max(0.0,distance_px-radius)/(radius*5.0+u.tuning.x);
        let likelihood = exp(-cost);
        if seed.settings.x > 0.0 { score.x = max(score.x, likelihood); }
        else { score.y = max(score.y, likelihood); }
    }
    textureStore(output,id.xy,score);
}

// Estimate local background from paths reaching the frame boundary without
// crossing a high contrast edge. Enclosed regions may have quite different
// colours (e.g. a sleeve, skin and hair). A straight path through open
// background is weak evidence even when the colour matches the brush.
@compute @workgroup_size(8,8)
fn region(@builtin(global_invocation_id) id:vec3u) {
    let pixel = u.roi.xy + vec2i(id.xy);
    if any(pixel >= u.roi.zw) {return;}
    let p = vec2f(pixel)+0.5;
    var s = textureLoad(scores,id.xy,0);
    let rgb = fx_sample(current,u.current,p,true);
    let extent = vec2f(u.current.size)/u.current.scale;
    let lo = u.current.origin+0.5;
    let hi = u.current.origin+extent-0.5;
    let directions = array<vec2f,8>(
        vec2f(1,0),vec2f(-1,0),vec2f(0,1),vec2f(0,-1),
        vec2f(1,1),vec2f(-1,1),vec2f(1,-1),vec2f(-1,-1));
    var enclosure=0.0;
    for (var i=0;i<8;i++) {
        let d=directions[i];
        let span=select(p-lo,hi-p,d>vec2f(0.0));
        let len=min(min(extent.x,extent.y)*0.20,min(select(span.x,span.y,d.x==0.0),select(span.y,span.x,d.y==0.0)));
        var barrier=0.0;
        for(var j=1;j<=5;j++){
            let q=p+d*(len*f32(j)*0.20);
            let other=fx_sample(current,u.current,q,true);
            barrier=max(barrier,distance(rgb,other));
        }
        enclosure+=smoothstep(0.15,0.38,barrier);
    }
    let edge_distance=min(p-lo,hi-p);
    let margin=min(edge_distance.x,edge_distance.y)/min(extent.x,extent.y);
    // Large smooth areas with an open path to the outside are background
    // candidates. Avoid treating a nearby foreground contour as enclosure.
    let interior=smoothstep(6.05,7.65,enclosure)*mix(0.15,1.0,smoothstep(0.,0.075,margin));
    let capacity=max(s.x*1.45, min(s.w*1.15,0.045+interior*0.87));
    let negative=max(0.0,s.y-0.34);
    // Preserve direct marks but do not flood from them.
    s.w=select(clamp(capacity-negative,0.0,1.0),0.0,s.y>1.0 || s.x>2.5);
    s.x=select(s.x,min(s.x*0.83,0.80),s.x<1.5);
    textureStore(output,id.xy,s);
}

// Suppress isolated paths and close narrow gaps across surface texture.
@compute @workgroup_size(8,8)
fn regularize(@builtin(global_invocation_id) id:vec3u) {
    let p=vec2i(id.xy);
    let size=u.roi.zw-u.roi.xy;
    if any(p>=size) {return;}
    var s=textureLoad(scores,p,0);
    if max(s.x,s.y)<1.5 {
        var sum = 0.0;
        let radius=max(1,min(size.x,size.y)/120);
        for(var j=-2;j<=2;j++) {
            for(var i=-2;i<=2;i++) {
                let q=clamp(p+vec2i(i,j)*radius,vec2i(0),size-1);
                sum+=textureLoad(scores,q,0).w;
            }
        }
        s.w=mix(s.w,sum/25.0,0.69);
    }
    textureStore(output,id.xy,s);
}

// Approximate a widest path from the foreground. Midpoint checks prevent
// long jumps between objects separated by a band of background.
@compute @workgroup_size(8,8)
fn connect(@builtin(global_invocation_id) id:vec3u) {
    let p=vec2i(id.xy);
    let size=u.roi.zw-u.roi.xy;
    if any(p>=size) {return;}
    var s=textureLoad(scores,p,0);
    if s.x<s.w && s.w>0.24 {
        let stride=i32(u.flags.x);
        let center=fx_sample(current,u.current,vec2f(p+u.roi.xy)+0.5,true).rgb;
        for(var i=0;i<8;i++){
            let dir=array<vec2i,8>(vec2i(1,0),vec2i(-1,0),vec2i(0,1),vec2i(0,-1),
                vec2i(1,1),vec2i(-1,1),vec2i(1,-1),vec2i(-1,-1))[i];
            let q=p+dir*stride;
            if any(q<vec2i(0)) || any(q>=size) {continue;}
            let other=textureLoad(scores,q,0);
            var strength=min(other.x,min(other.w,s.w));
            if strength<=s.x {continue;}
            if stride>=2 {strength=min(strength,textureLoad(scores,p+dir*(stride/2),0).w);}
            if stride>=4 {
                strength=min(strength,textureLoad(scores,p+dir*(stride/4),0).w);
                strength=min(strength,textureLoad(scores,q-dir*(stride/4),0).w);
            }
            let neighbour=fx_sample(current,u.current,vec2f(q+u.roi.xy)+0.5,true).rgb;
            let delta=distance(center,neighbour);
            var penalty=0.13*smoothstep(0.18,0.95,delta);
            if stride>=4 {
                // A thin intervening object must not bridge two similarly
                // coloured surfaces on opposite sides of its silhouette.
                let mid=fx_sample(current,u.current,vec2f(p+dir*(stride/2)+u.roi.xy)+0.5,true).rgb;
                let detour=distance(center,mid)+distance(mid,neighbour)-delta;
                penalty+=0.10*smoothstep(0.25,1.15,detour);
            }
            let travel=length(vec2f(dir*stride))/f32(min(size.x,size.y));
            s.x=max(s.x,strength-penalty-travel*0.25-0.002);
        }
    }
    textureStore(output,id.xy,s);
}

// (signed confidence, painted trimap coverage, reference-frame confidence).
fn matte_at(p: vec2f) -> vec3f {
    if u.flags.y != 0u {
        let c = fx_bilinear(scores,u.base,p,true);
        // 2: frozen before the RGB channels, the confidence is in alpha.
        if u.flags.y == 2u { return vec3f(c.a-0.5,0.0,c.a); }
        return vec3f(c.r-0.5,c.g,c.b);
    }
    let coord=clamp(vec2i(floor(p))-u.roi.xy,vec2i(0),u.roi.zw-u.roi.xy-1);
    let s=textureLoad(scores,coord,0);
    return vec3f(clamp(s.x-s.y,-0.5,0.5),s.z,clamp(s.w-s.y+0.5,0.0,1.0));
}

@compute @workgroup_size(8,8)
fn resolve(@builtin(global_invocation_id) id:vec3u) {
    let pixel=u.roi.xy+vec2i(id.xy);
    if any(pixel>=u.roi.zw){return;}
    let p=vec2f(pixel)+0.5;
    let m=matte_at(p);
    if u.flags.z!=0u {
        let a=m.x+0.5;
        textureStore(output,id.xy,vec4f(a,m.y,m.z,1.0)); return;
    }
    let src=fx_sample(current,u.current,p,true);
    var a=smoothstep(-u.tuning.z,u.tuning.z,m.x+u.tuning.w);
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
                sum+=w*smoothstep(-u.tuning.z,u.tuning.z,v+u.tuning.w);weight+=w;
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
    if u.flags.w!=0u {a=1.0-a;}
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
                var v=smoothstep(-u.tuning.z,u.tuning.z,matte_at(p+d).x+u.tuning.w);
                if u.flags.w!=0u {v=1.0-v;}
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
