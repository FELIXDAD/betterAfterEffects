// Channel effects that mix a layer with another one or with numbers, as in AE 26.2.1
// (tests/ae/cases-channel.json).
fn bae_unpremultiply(c: vec4f) -> vec4f { return fx_unpremult(c); }
fn from_layer(p: vec2f, stretch: bool) -> vec4f {
    return sample_layer(map_a, u.images[1], p, stretch);
}
// Those that AE draws in 16 bits at most take no more than white in a 32 bpc project.
fn no_brighter(c: vec4f) -> vec4f { return saturate(fx_unpremult(c)); }

// Arithmetic and Compound Arithmetic count in whole numbers up to 255, at every depth.
fn whole(c: vec4f) -> vec4f { return clamp(round(c * 255.0), vec4f(0.0), vec4f(255.0)); }
fn times(x: vec3f, y: vec3f) -> vec3f { return x * y / 255.0; }
fn doubled(x: vec3f, y: vec3f) -> vec3f { // y is the one that chooses
    let t = 2.0 * y - 256.0;
    return select(round(x + t - times(x, t)), round(times(2.0 * x, y)), y < vec3f(128.0));
}
// The operators of Arithmetic by their place in its menu (its Min keeps the higher number and
// its Max the lower one), then the ones that only Compound Arithmetic has.
fn operate(x: vec3f, y: vec3f, kind: u32) -> vec3f {
    let none = vec3f(0.0);
    switch kind {
        case 1u: { return vec3f(vec3u(x) & vec3u(y)); }
        case 2u: { return vec3f(vec3u(x) | vec3u(y)); }
        case 3u: { return vec3f(vec3u(x) ^ vec3u(y)); }
        case 4u: { return x + y; }
        case 5u: { return x - y; }
        case 6u: { return abs(x - y); }
        case 7u: { return max(x, y); }
        case 8u: { return min(x, y); }
        case 9u: { return select(x, none, x > y); }
        case 10u: { return select(x, none, x <= y); }
        case 11u: { return select(none, vec3f(255.0), x > y); }
        case 12u: { return floor(times(x, y) + 0.002); }
        case 13u: { return round(x + y - times(x, y)); }
        case 15u: { return doubled(x, y); }
        case 16u: { return doubled(y, x); }
        default: { return y; }
    }
}
fn wrapped(v: vec3f) -> vec3f { return v - 256.0 * floor(v / 256.0); }
fn compound(x: vec3f, y: vec3f, choice: u32, overflow: u32) -> vec3f {
    // (Its Overlay is a hard light and the other way round.)
    let kinds = array<u32, 15>(14, 4, 5, 12, 6, 1, 2, 3, 14, 14, 8, 7, 13, 15, 16);
    let r = operate(x, y, kinds[clamp(choice, 1u, 15u) - 1u]);
    if overflow == 2u { return wrapped(r); }
    if overflow == 3u && choice == 2u { return floor(0.5 * r); }
    if overflow == 3u && choice == 3u { return floor(0.5 * (r + 255.0)); }
    return clamp(r, vec3f(0.0), vec3f(255.0));
}

// The channel of Calculations, in all three colours.
fn selection(c: vec4f, channel: u32, invert: bool) -> vec4f {
    var s = c;
    if invert { s = vec4f(1.0 - c.rgb, select(c.a, 1.0 - c.a, channel == 6u)); }
    if channel == 2u { s = vec4f(vec3f(fx_luma(s.rgb)), s.a); }
    if channel >= 3u { s = vec4f(vec3f(s[min(channel - 3u, 3u)]), s.a); }
    return s;
}
// `top` over `base`, both straight. Modes as in generated_blend.wgsl, then the classic ones
// (30 to 32), those that change the alpha (33 to 38) and the opposite order (39).
fn composite(base: vec4f, top: vec4f, opacity: f32, mode: u32) -> vec4f {
    let a = top.a * opacity;
    let under = base.rgb * base.a;
    let over = top.rgb * a;
    let cover = a + base.a * (1.0 - a);
    var own = 0.0;
    var seen = vec3f(0.0);
    switch mode {
        case 1u: { return vec4f(over, a); }
        case 33u: { return vec4f(under, base.a) * a; }
        case 34u: { return vec4f(under, base.a) * (fx_luma(top.rgb) * a); }
        case 35u: { return vec4f(under, base.a) * (1.0 - a); }
        case 36u: { return vec4f(under, base.a) * (1.0 - fx_luma(top.rgb) * a); }
        // The layer below fills only what is left.
        case 37u: { let sum = min(1.0, base.a + a); return vec4f(base.rgb * (sum - a) + over, sum); }
        // The colour as it is without its alpha.
        case 38u: { return vec4f(under * (1.0 - a) + top.rgb * opacity, cover); }
        case 39u: { return vec4f(under + over * (1.0 - base.a), cover); }
        // These mix colours that already have their alpha.
        case 4u: { return vec4f(under + over, cover); }
        case 30u: {
            let burnt = burn(1.0 - base.a + under, 1.0 - a + over) - 1.0 + cover;
            return vec4f(max(burnt, vec3f(0.0)), cover);
        }
        case 31u: { return vec4f(dodge(under, over), cover); }
        case 32u: { return vec4f(abs(under - over), cover); }
        // These see all that is there so far.
        case 19u, 20u, 21u, 22u: {
            let there = (under + (1.0 - base.a) * over) / max(cover, 1e-6);
            switch mode {
                case 19u: { seen = set_lum(set_sat(top.rgb, sat(there)), lum(there)); }
                case 20u: { seen = set_lum(set_sat(there, sat(top.rgb)), lum(there)); }
                case 21u: { seen = set_lum(top.rgb, lum(there)); }
                default: { seen = set_lum(there, lum(top.rgb)); }
            }
            own = cover;
        }
        case 23u: { seen = max(base.rgb + top.rgb - 1.0, vec3f(0.0)); own = base.a; }
        case 25u: { seen = saturate(base.rgb + 2.0 * top.rgb - 1.0); own = base.a; }
        case 26u: { // black and white win over the other extreme
            seen = select(dodge(base.rgb, 2.0 * top.rgb - 1.0), burn(base.rgb, 2.0 * top.rgb), top.rgb <= vec3f(0.5));
            seen = select(select(seen, vec3f(1.0), top.rgb >= vec3f(1.0)), vec3f(0.0), top.rgb <= vec3f(0.0));
            own = base.a;
        }
        case 28u: { // two that make exactly white: up to the darker of them
            seen = select(vec3f(0.0), vec3f(1.0), base.rgb + top.rgb > select(vec3f(0.999), vec3f(1.001), top.rgb > vec3f(0.5)));
            own = base.a;
        }
        default: {
            // (A sum goes past white in 32 bpc.)
            return generated_blend(vec4f(under, base.a), top.rgb, a, select(mode, 4u, mode == 24u && u.store == 1u));
        }
    }
    return vec4f((1.0 - a) * under + a * mix(top.rgb, seen, own), cover);
}

fn shade(p: vec2f) -> vec4f {
    let b = fx_sample(input_tex, u.images[0], p, false);
    switch u.stage {
        case 1u: { // Arithmetic
            let x = whole(fx_unpremult(b));
            var r = operate(x.rgb, round(vec3f(value(2), value(3), value(4))), u32(value(1)));
            r = select(wrapped(r), clamp(r, vec3f(0.0), vec3f(255.0)), enabled(5));
            return vec4f(r * x.a / 65025.0, x.a / 255.0);
        }
        case 2u: { // Blend: with the other layer's alpha, whatever the mode; without one, nothing
            let own = no_brighter(b);
            let top = no_brighter(from_layer(p, value(4) == 2.0));
            let x = fx_hsl(own.rgb);
            let y = fx_hsl(top.rgb);
            let colored = sat(top.rgb) > 0.0005;
            var rgb = top.rgb;
            switch u32(value(2)) {
                case 2u: { rgb = select(own.rgb, fx_rgb(vec3f(y.xy, x.z)), colored); }
                case 3u: { rgb = select(own.rgb, fx_rgb(vec3f(y.x, x.yz)), colored); }
                case 4u: { rgb = min(own.rgb, top.rgb); }
                case 5u: { rgb = max(own.rgb, top.rgb); }
                default: {}
            }
            return mix(vec4f(rgb * top.a, top.a), vec4f(own.rgb * own.a, own.a), value(3));
        }
        case 3u: { // Calculations
            let base = selection(no_brighter(b), u32(value(2)), enabled(3));
            let top = selection(no_brighter(from_layer(p, enabled(10))), u32(value(7)), enabled(9));
            let modes = array<u32, 37>(2, 1, 2, 14, 5, 12, 30, 2, 4, 15, 6, 11, 31, 2, 7, 8, 9, 25, 26, 27, 2, 16, 32, 17, 2, 19, 20, 21, 22, 2, 33, 34, 35, 36, 2, 37, 38);
            // Preserve Transparency: no more of the second layer than there is of the first.
            let opacity = value(8) * select(1.0, base.a, enabled(13));
            let out = composite(base, top, opacity, modes[clamp(u32(value(12)), 1u, 37u) - 1u]);
            return vec4f(clamp(out.rgb, vec3f(0.0), vec3f(out.a)), out.a);
        }
        case 4u: { // Compound Arithmetic; without stretching, from the top left corner
            let x = whole(fx_unpremult(b));
            let image = u.images[1];
            var other = from_layer(p, true);
            if !enabled(5) && image.size.x != 0u {
                other = fx_bilinear(map_a, image, image.origin + p - vec2f(u.layer.xy), false);
            }
            let y = whole(fx_unpremult(other));
            let choice = u32(value(2));
            let overflow = u32(value(4));
            var r = vec4f(compound(x.rgb, y.rgb, choice, overflow), compound(x.aaa, y.aaa, choice, overflow).r);
            // Lighter and Darker choose between whole pixels.
            let brighter = lum(y.rgb) - lum(x.rgb);
            if choice == 9u { r = select(x, y, brighter > 0.002); }
            if choice == 10u { r = select(x, y, brighter < -0.002); }
            switch u32(value(3)) {
                case 2u: {}
                case 3u: { r = vec4f(x.rgb, r.a); }
                default: { r.a = x.a; }
            }
            r = round(mix(r, x, value(6) * 0.01));
            return vec4f(r.rgb * r.a / 65025.0, r.a / 255.0);
        }
        default: { // CC Composite (its Linear Light is a Linear Dodge)
            let base = fx_unpremult(b);
            let choice = clamp(u32(value(2)), 1u, 41u);
            let modes = array<u32, 41>(1, 39, 2, 2, 14, 5, 23, 12, 30, 2, 4, 15, 6, 24, 11, 31, 2, 7, 8, 9, 24, 26, 27, 28, 2, 16, 32, 17, 2, 19, 20, 21, 22, 2, 33, 34, 35, 36, 2, 37, 38);
            let out = composite(base, fx_unpremult(from_layer(p, false)), value(1) * 0.01, modes[choice - 1u]);
            // RGB Only does nothing in the modes that are about the alpha.
            if enabled(3) && choice < 35u { return vec4f(fx_unpremult(out).rgb * b.a, b.a); }
            return out;
        }
    }
}
