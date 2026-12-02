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
    let b=clamp(value(6u)*0.01,0.0,0.5);
    switch mode {
        // Stereo Pair (Side by Side): each view squeezed into its half.
        case 1u: {
            let x=(p.x-lo.x)/max(size.x,1.0);
            if x<0.5 { return view(true,vec2f(lo.x+x*2.0*size.x,p.y)); }
            return view(false,vec2f(lo.x+(x-0.5)*2.0*size.x,p.y));
        }
        // Over Under: the left view on top.
        case 2u: {
            let y=(p.y-lo.y)/max(size.y,1.0);
            if y<0.5 { return view(true,vec2f(p.x,lo.y+y*2.0*size.y)); }
            return view(false,vec2f(p.x,lo.y+(y-0.5)*2.0*size.y));
        }
        // Interlaced Upper L Lower R: even lines left, odd lines right.
        case 3u: {
            let line=u32(floor((p.y-lo.y)/max(u.scale,1e-3)));
            return view(line%2u==0u,p);
        }
        // Difference.
        case 4u: {
            let l=view(true,p); let r=view(false,p);
            return output(abs(l.rgb-r.rgb),max(l.a,r.a));
        }
        // Red Green LR / Red Blue LR: each view's luminance in its colour.
        case 6u, 7u: {
            let l=view(true,p); let r=view(false,p);
            let rl=luma(r);
            let c=select(vec3f(luma(l),0.0,rl),vec3f(luma(l),rl,0.0),mode==6u);
            return output(c,max(l.a,r.a));
        }
        // Balanced Red Green / Red Blue: Balance mixes some of each view's
        // other channels in, against ghosting.
        case 9u, 10u: {
            let l=view(true,p); let r=view(false,p);
            let left=mix(luma(l),l.r,b);
            let right=select(mix(luma(r),r.b,b),mix(luma(r),r.g,b),mode==9u);
            let c=select(vec3f(left,0.0,right),vec3f(left,right,0.0),mode==9u);
            return output(c,max(l.a,r.a));
        }
        // Balanced Colored Red Blue: the left view's red, the right view's
        // green and blue.
        case 12u: {
            let l=view(true,p); let r=view(false,p);
            let red=mix(l.r,luma(l),b);
            return output(vec3f(red,r.g,r.b),max(l.a,r.a));
        }
        default: { return view(true,p); }
    }
}
