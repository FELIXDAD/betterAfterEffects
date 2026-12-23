struct Burst {
    src: FxImage, map: FxImage, roi: vec4i,
    // The light; Intensity; the layer's diagonal.
    light: vec4f,
    // From where to where a pixel sees (it is at 1, the light at 0); Burst; Ray Length.
    reach: vec4f,
    tint: vec4f,
    // Set Color; the pass (0: all in one); Halo Alpha; how it is stored.
    flags: vec4f,
    // The step of two passes, in the logarithm of the distance; their samples.
    split: vec4f,
}
@group(0) @binding(0) var<uniform> u:Burst;
@group(0) @binding(1) var src:texture_2d<f32>;
@group(0) @binding(3) var out:texture_storage_2d<WORKING_FORMAT,write>;

fn seen(offset:vec2f)->vec4f {
    let c=fx_filtered(src,u.src,u.light.xy+offset+0.5);
    // Halo Alpha: what is half transparent, neither what is opaque nor what is clear.
    if u.flags.z!=0 {return c*(2.0*min(c.a,1.0-c.a)/max(c.a,0.000001));}
    return c;
}

@compute @workgroup_size(8,8)
fn main(@builtin(global_invocation_id) id:vec3u) {
    let p=vec2i(id.xy)+u.roi.xy;
    if any(p>=u.roi.zw){return;}
    let offset=vec2f(p)-u.light.xy;
    let dist=length(offset);
    let first=u.reach.x;
    let way=u.reach.y-first;
    var sum=vec4f(0);
    if u.flags.y==1 {
        let n=i32(u.split.y);
        for(var i=0;i<n;i++){
            sum+=seen(offset*exp(u.split.x*(f32(i)+0.5)/u.split.y));
        }
        textureStore(out,vec2i(id.xy),sum/u.split.y);
        return;
    }
    let fade=u.reach.z==2;
    let count=min(floor(0.71*dist*abs(way))+2.0,2048.0);
    var weights=0.0;
    if u.flags.y==0 {
        for(var i=0.0;i<count;i+=1.0){
            let weight=select(1.0,count-i,fade);
            sum+=weight*seen(offset*(first+way*i/count));
            weights+=weight;
        }
    } else {
        // The samples of one pass begin at its first point; steps lie around theirs.
        let begin=offset*(first-0.5*way/count);
        let n=i32(u.split.y);
        let far=exp(u.split.x*u.split.y)-1.0;
        var last=0.0;
        for(var i=0;i<n;i++){
            let scale=exp(u.split.x*f32(i));
            let t=(exp(u.split.x*f32(i+1))-1.0)/far;
            let weight=(t-last)*select(1.0,1.0-0.5*(t+last),fade);
            sum+=weight*seen(begin*scale);
            weights+=weight;
            last=t;
        }
    }
    sum/=weights;
    var gain=1.0;
    if u.reach.w>0 {gain+=u.light.z/(80.0/u.reach.w+12.8*dist/u.light.w);}
    var rgb=select(sum.rgb,u.tint.rgb*sum.a,u.flags.x!=0);
    if u.flags.w==2 {
        // In 8 bits the plug-in cuts off, of the average and of what is brighter.
        rgb=floor(floor(rgb*255.0+0.01)*gain+0.01)/255.0;
    } else {
        rgb*=gain;
    }
    let light=vec4f(rgb,sum.a);
    textureStore(out,vec2i(id.xy),fx_stored(light,u32(u.flags.w)));
}
