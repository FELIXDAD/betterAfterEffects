// Edge light (AE 26.2), per axis and summed (corners get both): light comes
// from u (straight up at Direction 0). An edge whose outward normal m is
// along an axis lights the layer T (1 + m.u) deep, falling off linearly with
// the distance d to it as (T (1 + m.u) - d) / (T (1.0625 - 0.0625 m.u)):
// twice as deep facing the light, not at all facing away.
fn ls_axis(p: vec2i, e: vec2i, uc: f32, t: f32, here: f32) -> f32 {
    let reach = i32(ceil(2.0 * t)) + 1;
    var best = 0.0;
    for (var side = -1; side <= 1; side += 2) {
        let mu = f32(side) * uc;
        let depth = t * (1.0 + mu);
        let div = t * (1.0625 - 0.0625 * mu);
        for (var k = 1; k <= reach; k++) {
            let drop = here - bae_load_input(p + e * (side * k)).a;
            best = max(best, max(drop, 0.0) * max(depth - (f32(k) - 0.5), 0.0) / div);
        }
    }
    return best;
}

fn ls_edge(p: vec2i, u: vec2f, t: f32) -> f32 {
    let here = bae_load_input(p).a;
    if t <= 0.0 || here <= 0.0 { return 0.0; }
    return ls_axis(p, vec2i(1, 0), u.x, t, here) + ls_axis(p, vec2i(0, 1), u.y, t, here);
}

@compute @workgroup_size(8, 8)
fn cc_light_sweep(@builtin(global_invocation_id) id: vec3u) {
    let p = bae_target_pixel(id);
    if !bae_in_target(p) { return; }
    let pos = vec2f(p) + 0.5;
    let src = bae_premultiply(bae_input_straight(bae_load_input(p)));
    let a = radians(params.direction);
    let normal = vec2f(cos(a),sin(a));
    // AE 26.2: the band fades over twice Width on each side of the line
    // through Center (pixel centres measured from Center + 0.5): Linear t,
    // Smooth smoothstep(t), Sharp t².
    let t = saturate(1.0-abs(dot(pos-params.center-0.5,normal))/max(bae_scale(params.width)*2.0,0.001));
    var band = t;
    if params.shape==2u {band=smoothstep(0.0,1.0,t);}
    if params.shape==3u {band=t*t;}
    let edge = ls_edge(p, vec2f(sin(a), -cos(a)), bae_scale(params.edge_thickness));
    let light = band*(params.sweep_intensity+edge*params.edge_intensity)*0.01;
    var rgb = src.rgb + params.light_color.rgb*src.a*light;
    if params.light_reception==2u {rgb=mix(src.rgb,params.light_color.rgb*src.a,saturate(light));}
    var result = vec4f(rgb,src.a);
    if params.light_reception==3u {result=vec4f(params.light_color.rgb,1)*src.a*saturate(light);}
    bae_store(p,bae_depth_clamp(result));
}
