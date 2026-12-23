// How much of the original stays (0–1): from `Grain::matte`, or the colour
// matching alone, which needs no pass of its own.
fn matte(p:vec2f,rgb:vec3f)->f32 {
    if has(3u) {return fx_sample(map_d,u.images[4],p,false).r;}
    let ids=blend_ids();
    if value(ids.x)<3. {return 0.;}
    let how=vec4f(value(ids.x),value(ids.z),value(ids.w),value(invert_id()));
    return matching(rgb,u.values[ids.y].rgb,how,(u.index&EIGHT_BITS)!=0u);
}
fn kept(p:vec2f,rgb:vec3f)->f32 {
    let amount=value(amount_id())*0.01;
    if amount==0. {return 0.;}
    return amount*matte(p,rgb);
}
const EIGHT_BITS:u32=1u;
