// The Blending Matte of Add, Match and Remove Grain: how much of the original
// stays, from the colour matching (`colour.wgsl`) and the mask layer. As AE
// 26.2.1 has it, the same in all three. `Grain::matte` fills `values` (not by
// parameter here): 0 the colour matching's `how`; 1 the colour; 2 how both are
// combined, mask mode, mask placement, whether the project has 8 bits.
// The mask layer is centred on the layer or stretched to it. Beyond it there
// is nothing: black, and white when inverted.
fn masked(p:vec2f)->f32 {
    let size=vec2f(u.images[1].size)/u.images[1].scale;
    let bounds=vec2f(u.layer.zw-u.layer.xy);
    let xy=p-vec2f(u.layer.xy);
    let stretched=clamp(xy*size/max(bounds,vec2f(1.)),vec2f(0.5),max(size-0.5,vec2f(0.5)));
    let at=select(xy-floor(0.5*(bounds-size)),stretched,u.values[2].z==2.);
    let c=aux_a(u.images[1].origin+at);
    let mode=u32(u.values[2].y);
    let m=select((c.r+c.g+c.b)/3.,c.a,mode==2u||mode==4u);
    return select(m,1.-m,mode>=3u);
}
fn evaluate(p:vec2f)->vec4f {
    let how=u.values[0];
    let options=u.values[2];
    var matched=1.;
    if how.x>=3. {matched=matching(src(p).rgb,u.values[1].rgb,how,options.w!=0.);}
    if !has(0u) {return gray(matched);}
    let mask=masked(p);
    if how.x<3. {return gray(mask);}
    return gray(select(matched*mask,1.-(1.-matched)*(1.-mask),options.x==2.));
}

// Blur Matte along an axis (`stage`: 0 across, 1 down): a Gaussian that ends
// 1.5 times its sigma away, the layer mirrored at its edges. `values`: 0 the
// pixels it covers (from, to), sigma (0: all alike); 1 taps to each side and
// their distance. A tap stands for the pixels nearer to it than to the others.
@compute @workgroup_size(8,8)
fn blur(@builtin(global_invocation_id) id:vec3u) {
    let xy=u.roi.xy+vec2i(id.xy);
    if any(xy>=u.roi.zw) {return;}
    let span=u.values[0];
    let count=i32(u.values[1].x);
    let gap=u.values[1].y;
    let across=u.stage==0u;
    let here=select(xy.y,xy.x,across);
    let first=select(u.layer.y,u.layer.x,across);
    let size=max(select(u.layer.w,u.layer.z,across)-first,1);
    let origin=vec2i(round(u.images[0].origin));
    var sum=0.;
    var total=0.;
    for(var i=-count;i<=count;i++) {
        let at=f32(i)*gap;
        var w=clamp((min(at+0.5*gap,span.y)-max(at-0.5*gap,span.x))/gap,0.,1.);
        if span.z>0. {w*=exp(-at*at/(2.*span.z*span.z));}
        var k=(here-first+i32(at))%(2*size);
        k=select(k,k+2*size,k<0);
        k=first+select(k,2*size-1-k,k>=size);
        // The matte's texels are the pixels.
        sum+=w*textureLoad(input_tex,select(vec2i(xy.x,k),vec2i(k,xy.y),across)-origin,0).r;
        total+=w;
    }
    textureStore(out_tex,vec2i(id.xy),gray(sum/total));
}
