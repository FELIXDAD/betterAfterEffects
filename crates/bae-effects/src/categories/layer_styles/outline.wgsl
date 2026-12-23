// The shadows, glows and bevels along a layer's outline, as AE 26.2.1 draws
// them (measured; `outline.rs`). The including shader gives `alpha_at(p)`, the
// layer's coverage of a texel, `soft_alpha(slot, p)`, a blurred image's, and
// `offsets_at(p, half)`: the offsets to the nearest texel the layer covers some
// of and to the nearest it leaves some of free (`half`: more or less than half
// of), FAR without one.
const FAR=4096.;
// What the image of the distance to the outline adds to `x` of a point found,
// and the offset to it.
const FOUND=1024.;
fn found(v: vec4f) -> vec2f {return v.xy-vec2f(FOUND,0)+v.zw;}

// A blurred image at `p`. Coverage alone (`alpha_mode` 3) is in its red
// channel.
fn style_soft(t: texture_2d<f32>, image: FxImage, p: vec2f) -> vec4f {
    let c=fx_bilinear(t,image,p,false);
    if image.alpha_mode==3u {return vec4f(0.,0.,0.,c.r);}
    return c;
}

// AE's distance between two texels: 12 for a step along an axis, 17 along a
// diagonal and 27 for a knight's move, in twelfths.
fn chamfer(d: vec2f) -> f32 {
    let long=max(abs(d.x),abs(d.y));
    let short=min(abs(d.x),abs(d.y));
    return select(long*(5./6.)+short*(7./12.),long+short*0.25,2.*short<=long);
}

// Its distance for strokes: the same steps at their true lengths.
fn steps(d: vec2f) -> f32 {
    let long=max(abs(d.x),abs(d.y));
    let short=min(abs(d.x),abs(d.y));
    return select((long-short)*sqrt(5.)+(2.*short-long)*sqrt(2.),long+short*(sqrt(5.)-2.),2.*short<=long);
}

// How far `p` is from the covered texels and from the free ones. A texel
// partly so is as far as the part that is not.
fn distances(p: vec2f, half: bool) -> vec2f {
    let v=offsets_at(p,half);
    var d=vec2f(FAR);
    if abs(v.x)<FAR {d.x=chamfer(v.xy)+select(1.-alpha_at(p+v.xy),0.,half);}
    if abs(v.z)<FAR {d.y=chamfer(v.zw)+select(alpha_at(p+v.zw),0.,half);}
    return d;
}

// The height of a bevel at `p`: 0 to 1 across the outline.
fn height(soft: u32, technique: u32, size: f32, p: vec2f) -> f32 {
    if technique==1u {return soft_alpha(soft,p);}
    let a=alpha_at(p);
    let d=distances(p,technique==3u);
    var along=select(select(a,1.-d.x,a<=0.),d.y,a>=1.);
    // Chisel Soft has a step across the outline.
    if technique==3u {along=select(-d.x,d.y,a>=0.5);}
    return 0.5+clamp(along/(2.*(size+1.)),-0.5,0.5);
}

// How steep the bevel is at `p`. Summed up, not kept in a table: Windows'
// shader compiler does not write a vector's component by a variable index.
fn slope(op: Op, p: vec2f) -> vec2f {
    let technique=u32(op.options.z);
    var sum=vec2f(0);
    for(var i=0u;i<9u;i++) {
        let d=vec2f(f32(i%3u),f32(i/3u))-1.;
        if all(d==vec2f(0)) {continue;}
        sum+=d*height(op.soft,technique,op.options.w,p+d);
    }
    return sum*op.light.z/6.;
}
// The light a slope gets (`side` -1: were it turned over); flat ground gets
// `level`.
fn facing(op: Op, steep: vec2f, side: f32) -> f32 {
    return saturate((op.geometry.z+side*dot(steep,op.light.xy))/sqrt(1.+dot(steep,steep)));
}
