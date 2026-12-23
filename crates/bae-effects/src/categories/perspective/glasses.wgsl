// AE's 3D Glasses: a left and a right view (layers, or this layer) combined
// for stereo viewing. Scene Convergence moves the left view right and the
// right one left, Vertical Alignment the left down and the right up: each by
// so many pixels, or half that share of the layer.
fn views_offset()->vec2f {
    let d=vec2f(value(3u),value(7u));
    if value(8u)<=1.5 { return d*u.scale; }
    return floor(d*0.005*vec2f(u.layer.zw-u.layer.xy)/u.scale+0.5)*u.scale;
}
fn on_layer(p:vec2f)->bool { return all(p>=vec2f(u.layer.xy)) && all(p<vec2f(u.layer.zw)); }
// Beside each other a view that is not chosen is empty; laid over each other
// it is this layer.
fn view(left:bool,p:vec2f,over:bool)->vec4f {
    let first=left!=enabled(4u);
    let at=p+views_offset()*select(1.,-1.,left);
    if first && has(0u) { return aux_a(at); }
    if !first && has(1u) { return aux_b(at); }
    if over { return src(at); }
    return vec4f(0);
}
fn evaluate(p:vec2f)->vec4f {
    if !has(0u) && !has(1u) { return vec4f(0); }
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
        // Interlace Upper L Lower R: even lines left, odd lines right.
        case 3u: {
            let line=u32(floor((p.y-lo.y)/max(u.scale,1e-3)));
            if line%2u!=0u { which=2u; }
        }
        case 4u, 6u, 7u, 9u, 10u, 12u: { which=3u; }
        default: {}
    }
    // Where one view ends there is nothing, of the other either.
    let d=views_offset();
    if !on_layer(at-d) || !on_layer(at+d) { return vec4f(0); }
    var l=vec4f(0.0);
    var r=vec4f(0.0);
    if which!=2u { l=view(true,at,which==3u); }
    if which!=1u { r=view(false,at,which==3u); }
    if which==1u { return output(l.rgb,l.a); }
    if which==2u { return output(r.rgb,r.a); }
    let b=clamp(value(6u)*0.01,0.0,0.5);
    // The views' transparent parts are black here.
    let x=l.rgb*l.a;
    let y=r.rgb*r.a;
    let alpha=(l.a+r.a)*0.5;
    let lx=dot(x,vec3f(0.299,0.587,0.114));
    let ly=dot(y,vec3f(0.299,0.587,0.114));
    // Balanced, against ghosting: lighter the darker both views are.
    let ghost=0.59*b*(1.-lx-ly);
    switch mode {
        // Difference.
        case 4u: { return output(abs(x-y),max(l.a,r.a)); }
        // Red Green LR / Red Blue LR: each view's luminance in its colour,
        // the green darker, as bright as the others look.
        case 6u: { return output(vec3f(lx,0.8*ly,0.),alpha); }
        case 7u: { return output(vec3f(lx,0.55*ly,ly),alpha); }
        case 9u: { return output(vec3f(lx+ghost,0.8*ly+ghost,0.),alpha); }
        case 10u: { return output(vec3f(0.905*lx,0.56*ly,ly)+ghost,alpha); }
        // Balanced Colored Red Blue: both views' colours, and with Balance the
        // left's brightness in red, the right's in green and blue.
        default: { return output((x+y)*0.5+b*(lx-ly)*vec3f(7.78,-4.85,-8.65),alpha); }
    }
}
