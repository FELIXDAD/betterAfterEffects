// As AE 26.2.1 (all 21 modes on 40,000 colours): most modes mix by the solid's Opacity.
// Color Dodge and Difference take the solid over black, Color Burn over white, and the
// last four over the layer's own colour, and are not mixed again.
fn solid_composite(c: vec4f, px: BaePixel) -> vec4f {
    let solid = params.color.rgb;
    let a = params.opacity * 0.01;
    let alpha = c.a * params.source_opacity * 0.01;
    let own = bae_unpremultiply(c).rgb;
    let over = mix(own, solid, a);
    var seen = vec3f(0.0);
    switch params.blending_mode {
        case 10u: { seen = dodge(solid * a, own); }
        case 11u: { seen = burn(1.0 - a * (1.0 - solid), own); }
        case 15u: { seen = abs(solid * a - own); }
        case 18u: { seen = set_lum(set_sat(own, sat(over)), lum(over)); }
        case 19u: { seen = set_lum(set_sat(over, sat(own)), lum(over)); }
        case 20u: { seen = set_lum(own, lum(over)); }
        case 21u: { seen = set_lum(over, lum(own)); }
        default: {
            // (2: the separators of the menu, which are Normal.)
            let mode = array<u32, 17>(2, 2, 4, 5, 6, 7, 8, 9, 2, 11, 12, 2, 14, 15, 16, 17, 2);
            let at = clamp(params.blending_mode, 1u, 17u) - 1u;
            return bae_depth_clamp(generated_blend(vec4f(solid * a, a), own, alpha, mode[at]));
        }
    }
    return bae_depth_clamp(vec4f(mix(solid * a, seen, alpha), alpha + a * (1.0 - alpha)));
}
