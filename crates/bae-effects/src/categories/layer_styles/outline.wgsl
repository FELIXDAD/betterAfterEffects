// The shadows, glows and bevels along a layer's outline, as AE 26.2.1 draws
// them (measured; `outline.rs`). The including shader gives `alpha_at(p)`, the
// layer's coverage of a texel, `soft_alpha(slot, p)`, a blurred image's, and
// `offsets_at(p, half)`: the offsets to the nearest texel the layer covers some
// of and to the nearest it leaves some of free (`half`: more or less than half
// of), FAR without one.
const FAR=4096.;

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

// The light the bevel's slope at `p` gets (`side` -1: were it turned over);
// flat ground gets `level`.
fn facing(op: Op, p: vec2f, side: f32) -> f32 {
    let technique=u32(op.options.z);
    var row: array<vec3f,3>;
    for(var y=0;y<3;y++) { for(var x=0;x<3;x++) {
        row[y][x]=height(op.soft,technique,op.options.w,p+vec2f(f32(x-1),f32(y-1)));
    }}
    let rows=row[0]+row[1]+row[2];
    let columns=row[2]-row[0];
    let slope=vec2f(rows.z-rows.x,columns.x+columns.y+columns.z)*op.light.z*side/6.;
    return saturate((op.geometry.z+dot(slope,op.light.xy))/sqrt(1.+dot(slope,slope)));
}
