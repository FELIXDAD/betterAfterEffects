@compute @workgroup_size(8, 8)
fn cc_scale_wipe(@builtin(global_invocation_id) id: vec3u) {
    let p = bae_target_pixel(id);
    if !bae_in_target(p) { return; }
    let pos = vec2f(p) + 0.5;
    let src = bae_premultiply(bae_input_straight(bae_load_input(p)));
    if params.stretch==0.0 {bae_store(p,src);return;}
    // As AE's plug-in: Stretch is per half the layer's diagonal, and what is drawn
    // out nears a limit.
    let bounds=vec2f(frame.layer_bounds.max-frame.layer_bounds.min);
    let stretch=params.stretch*2.0/max(length(bounds),1.0);
    let a=radians(params.direction);
    let axis=vec2f(sin(a),-cos(a))*sign(stretch);
    let q=max(dot(pos-0.5-params.center,axis),0.0);
    let drawn=q*abs(stretch);
    let uv=pos-axis*q*drawn/(1.0+drawn);
    bae_store(p,bae_depth_clamp(bae_premultiply(bae_input_straight(bae_sample_input(uv)))));
}
