// AE's 3D Glasses: a left and a right view (layers, or this layer) combined
// for stereo viewing. Scene Convergence moves the views apart horizontally,
// Vertical Alignment vertically (pixels or % of the source's width).
fn views_offset()->vec2f {
    var d=vec2f(value(3u),value(7u));
    if value(8u)>1.5 { d=d*0.01*f32(u.layer.z-u.layer.x); }
    return d*0.5*u.scale;
}
fn view(left:bool,p:vec2f)->vec4f {
    let swap=enabled(4u);
    let d=views_offset();
    let first=left!=swap;
    if first {
        if has(0u) { return aux_a(p+d); }
        return src(p+d);
    }
    if has(1u) { return aux_b(p-d); }
    return src(p-d);
}
fn luma(c:vec4f)->f32 { return dot(c.rgb,vec3f(0.299,0.587,0.114)); }
fn evaluate(p:vec2f)->vec4f {
    let mode=u32(round(value(5u)));
    let lo=vec2f(u.layer.xy);
    let size=vec2f(u.layer.zw-u.layer.xy);
    // Where the views are read, and which: 1 the left, 2 the right, 3 both.
    // Each view is sampled once at the end, not once per case: the compiler
    // inlines every view() (four bilinear reads of five loads each), and the
    // per-case version was about 300 inlined loads, which crashed WARP (the
    // software D3D12 device) and made the kernel slow to build everywhere.
    var at=p;
    var which=1u;
    switch mode {
        // Stereo Pair (Side by Side): each view squeezed into its half.
        case 1u: {
            let x=(p.x-lo.x)/max(size.x,1.0);
            if x<0.5 {
                at=vec2f(lo.x+x*2.0*size.x,p.y);
            } else {
                at=vec2f(lo.x+(x-0.5)*2.0*size.x,p.y);
                which=2u;
            }
        }
        // Over Under: the left view on top.
        case 2u: {
            let y=(p.y-lo.y)/max(size.y,1.0);
            if y<0.5 {
                at=vec2f(p.x,lo.y+y*2.0*size.y);
            } else {
                at=vec2f(p.x,lo.y+(y-0.5)*2.0*size.y);
                which=2u;
            }
        }
        // Interlaced Upper L Lower R: even lines left, odd lines right.
        case 3u: {
            let line=u32(floor((p.y-lo.y)/max(u.scale,1e-3)));
            if line%2u!=0u { which=2u; }
        }
        case 4u, 6u, 7u, 9u, 10u, 12u: { which=3u; }
        default: {}
    }
    var l=vec4f(0.0);
    var r=vec4f(0.0);
    if which!=2u { l=view(true,at); }
    if which!=1u { r=view(false,at); }
    if which==1u { return l; }
    if which==2u { return r; }
    let b=clamp(value(6u)*0.01,0.0,0.5);
    switch mode {
        // Difference.
        case 4u: { return output(abs(l.rgb-r.rgb),max(l.a,r.a)); }
        // Red Green LR / Red Blue LR: each view's luminance in its colour.
        case 6u, 7u: {
            let rl=luma(r);
            let c=select(vec3f(luma(l),0.0,rl),vec3f(luma(l),rl,0.0),mode==6u);
            return output(c,max(l.a,r.a));
        }
        // Balanced Red Green / Red Blue: Balance mixes some of each view's
        // other channels in, against ghosting.
        case 9u, 10u: {
            let left=mix(luma(l),l.r,b);
            let right=select(mix(luma(r),r.b,b),mix(luma(r),r.g,b),mode==9u);
            let c=select(vec3f(left,0.0,right),vec3f(left,right,0.0),mode==9u);
            return output(c,max(l.a,r.a));
        }
        // Balanced Colored Red Blue (12): the left view's red, the right
        // view's green and blue.
        default: {
            let red=mix(l.r,luma(l),b);
            return output(vec3f(red,r.g,r.b),max(l.a,r.a));
        }
    }
}
