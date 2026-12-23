// As AE 26.2.1 (all 21 modes, at several opacities of both). Most modes are the layer over
// the solid; these take the premultiplied colours: Add, Color Dodge and Difference the solid
// and the layer over black, Color Burn both over white, and the last four the layer on the
// solid over the layer.
fn solid_composite(c: vec4f, px: BaePixel) -> vec4f {
    let a = params.opacity * 0.01;
    let solid = params.color.rgb * a;
    let alpha = c.a * params.source_opacity * 0.01;
    let own = bae_unpremultiply(c).rgb;
    let layer = own * alpha;
    let cover = alpha + a * (1.0 - alpha);
    let over = (solid + (1.0 - a) * layer) / max(cover, 1e-6);
    var seen = vec3f(0.0);
    switch params.blending_mode {
        case 3u: { return bae_depth_clamp(vec4f(layer + solid, cover)); }
        case 10u: { return bae_depth_clamp(vec4f(min(dodge(solid, layer), vec3f(cover)), cover)); }
        case 11u: {
            let burnt = burn(1.0 - a + solid, 1.0 - alpha + layer);
            return bae_depth_clamp(vec4f(max(burnt - 1.0 + cover, vec3f(0.0)), cover));
        }
        case 15u: { return bae_depth_clamp(vec4f(abs(solid - layer), cover)); }
        case 18u: { seen = set_lum(set_sat(own, sat(over)), lum(over)); }
        case 19u: { seen = set_lum(set_sat(over, sat(own)), lum(over)); }
        case 20u: { seen = set_lum(own, lum(over)); }
        case 21u: { seen = set_lum(over, lum(own)); }
        default: {
            // (2: the separators of the menu, which are Normal.)
            let mode = array<u32, 17>(2, 2, 4, 5, 6, 7, 8, 9, 2, 11, 12, 2, 14, 15, 16, 17, 2);
            let at = clamp(params.blending_mode, 1u, 17u) - 1u;
            return bae_depth_clamp(generated_blend(vec4f(solid, a), own, alpha, mode[at]));
        }
    }
    return bae_depth_clamp(vec4f((1.0 - alpha) * solid + alpha * mix(own, seen, cover), cover));
}
