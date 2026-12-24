// As AE 26.2.1 (tests/ae/cases-channel.json). Its YUV is video's: brightness from 16 to 235
// and the two colours from 16 to 239 around 127.5, of 255.
const YUV_LOW: vec3f = vec3f(16.0, 127.5, 127.5) / 255.0;
const YUV_SPAN: vec3f = vec3f(219.0, 223.0 / 1.772, 223.0 / 1.402) / 255.0;
fn shade(p: vec2f) -> vec4f {
    let base = fx_unpremult(fx_sample(input_tex, u.images[0], p, false));
    var c = base;
    if enabled(2) && u.images[1].size.x != 0u {
        c = fx_unpremult(sample_layer(map_a, u.images[1], p, true));
    }
    let source = i32(value(5));
    let choice = i32(value(6));
    let hsl = fx_hsl(c.rgb);
    let y = fx_luma(c.rgb);
    let lo = min(c.r, min(c.g, c.b));
    let hi = max(c.r, max(c.g, c.b));
    var rgb = base.rgb;
    var a = base.a;
    if source <= 5 {
        a = c.a;
        switch source {
            case 1: { rgb = hsl.xzy; }
            case 2: { rgb = fx_rgb(c.rbg); }
            case 3: { rgb = YUV_LOW + YUV_SPAN * vec3f(y, c.b - y, c.r - y); }
            case 4: {
                let v = (c.rgb - YUV_LOW) / YUV_SPAN;
                rgb = v.x + vec3f(v.z, -(0.114 * v.y + 0.299 * v.z) / 0.587, v.y);
            }
            default: { rgb = c.rgb * c.a; }
        }
        if enabled(7) { rgb = 1.0 - rgb; }
    } else {
        var v = 0.0;
        switch source {
            case 7: { v = c.r; }
            case 8: { v = c.g; }
            case 9: { v = c.b; }
            case 10: { v = c.a; }
            case 12: { v = hsl.x; }
            case 13: { v = hsl.z; }
            case 14: { v = y; }
            case 15: { v = hsl.y; }
            case 16: { v = hi - lo; }
            case 18: { v = lo; }
            case 19: { v = hi; }
            default: {}
        }
        if enabled(7) { v = 1.0 - v; }
        // "Only": the other channels say nothing.
        let only = choice >= 10;
        if only { rgb = vec3f(0.0); }
        switch select(choice, choice - 9, only) {
            case 1: { rgb.r = v; }
            case 2: { rgb.g = v; }
            case 3: { rgb.b = v; }
            case 4: { a = v; rgb = select(rgb, vec3f(1.0), only); }
            case 6: { rgb = fx_rgb(vec3f(v, select(fx_hsl(rgb).yz, vec2f(1.0, 0.5), only))); }
            case 7: { rgb = select(fx_rgb(vec3f(fx_hsl(rgb).xy, v)), vec3f(v), only); }
            case 8: { let h = select(fx_hsl(rgb), vec3f(0.0, 0.0, 0.5), only); rgb = fx_rgb(vec3f(h.x, v, h.z)); }
            default: {}
        }
    }
    if enabled(8) { a = 1.0; }
    return vec4f(rgb * a, a);
}
