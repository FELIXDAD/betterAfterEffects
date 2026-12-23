fn auto_point(i:u32)->vec2f {
    let uv=fract((f32(i)+0.5)*vec2f(0.618034,0.414214));
    return mix(vec2f(u.layer.xy),vec2f(u.layer.zw),0.1+0.8*uv);
}
fn sample_boxes(p:vec2f, base:u32)->bool {
    for(var i=0u;i<u32(value(count_id()));i++){
        var center=auto_point(i);
        if value(selection_id())==2.{center=u.values[base+i].xy;}
        let d=abs(p-center)-value(size_id())*u.scale*0.5;
        let edge=max(d.x,d.y);if edge<0. && edge>=-1.{return true;}
    }
    return false;
}
fn evaluate(p:vec2f)->vec4f {
    let c=src(p);
    let view=u32(value(view_id()));
    if view==mask_view(){return gray(matte(p,c.rgb));}
    if view==2u || (mask_view()==4u && view==3u){
        if sample_boxes(p,select(first_point(),70u,view==3u)){return u.values[sample_box_id()];}
        if mask_view()==4u && view==2u && has(2u){
            let uv=(p-vec2f(u.layer.xy))/max(vec2f(u.layer.zw-u.layer.xy),vec2f(1.));
            let ref_pixel=aux_c(u.images[3].origin+uv*vec2f(u.images[3].size)/u.images[3].scale);
            return output(ref_pixel.rgb,ref_pixel.a);
        }
        return output(c.rgb,c.a);
    }
    if view==1u{
        let d=abs(p-u.values[center_id()].xy)-0.5*u.scale*vec2f(value(width_id()),value(height_id()));
        let edge=max(d.x,d.y);if edge>0.{return output(c.rgb,c.a);}
        if edge>=-1. && enabled(box_id()){return u.values[box_color_id()];}
    }
    let sigma=fx_load(map_a,u.images[1],vec2i(0),true).rgb;
    return output(mix(process(p,c,sigma),c.rgb,kept(p,c.rgb)),c.a);
}
