// CC Line Sweep as measured in AE 26.2.1. Lines of Thickness are stacked across
// the sweep, starting at the far side of the layer; line j hides everything
// before its edge (L + S·N)·t + S·(j − N), where L is the layer's extent along
// the sweep, N the whole lines across it and S = L·(1 − Slant/100)² the step
// between neighbouring lines. Each pixel's corner, turned into sweep space,
// covers a square 1.3934·(|cos| + |sin|) wide there.
fn cc_line_sweep(c:vec4f,px:BaePixel)->vec4f {
    let t=params.completion*0.01;
    if t<=0.0 { return c; }
    if t>=1.0 { return vec4f(0); }
    let a=radians(params.direction);
    // 180° sweeps left to right with the lines stacked from the bottom.
    let across_axis=vec2f(sin(a),-cos(a));
    let sweep=select(-1.0,1.0,params.flip_direction!=0u)*vec2f(cos(a),sin(a));
    let size=vec2f(frame.layer_bounds.max-frame.layer_bounds.min);
    let along=dot(abs(sweep),size);
    let across=dot(abs(across_axis),size);
    let corner=px.uv*size-0.5-0.5*size;
    let u=dot(corner,sweep)+0.5*along;
    let v=dot(corner,across_axis)+0.5*across;
    let thickness=max(1.0,bae_scale(params.thickness));
    let slack=1.0-params.slant*0.01;
    let step=along*slack*slack;
    let lines=floor(across/thickness);
    let travel=(along+step*lines)*t;
    let w=1.3934*(abs(cos(a))+abs(sin(a)));
    var cover=0.0;
    for (var j=floor((across-v-w)/thickness); j<=floor((across-v)/thickness); j+=1.0) {
        let inside=saturate((across-j*thickness-v)/w)-saturate((across-(j+1.0)*thickness-v)/w);
        let edge=travel+step*(j-lines);
        cover+=inside*saturate((u+w-edge)/w);
    }
    return c*cover;
}
