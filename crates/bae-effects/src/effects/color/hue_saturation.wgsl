// Hue/Saturation as AE 26.2 (see hue_saturation.rs for the model).
struct Range {
    // Outer, inner, inner, outer points in degrees.
    points: vec4<f32>,
    // Hue in turns, saturation gain - 1, lightness (-1..1).
    values: vec4<f32>,
}
struct HueSat {
    origin: vec2<i32>,
    store: u32,
    colorize: u32,
    // Hue in turns, saturation gain, lightness.
    master: vec4<f32>,
    // Hue in turns, saturation 0..1, lightness.
    tint: vec4<f32>,
    pad: vec4<f32>,
    ranges: array<Range, 6>,
}
@group(0) @binding(0) var<uniform> u: HueSat;
@group(0) @binding(1) var dst: texture_storage_2d<WORKING_FORMAT,write>;
@group(0) @binding(2) var src: texture_2d<f32>;

fn hs_hue_to_rgb(h: f32) -> vec3<f32> {
    let r = abs(h * 6.0 - 3.0) - 1.0;
    let g = 2.0 - abs(h * 6.0 - 2.0);
    let b = 2.0 - abs(h * 6.0 - 4.0);
    return clamp(vec3<f32>(r, g, b), vec3<f32>(0.0), vec3<f32>(1.0));
}

// Hue of `c` in turns (0 for greys).
fn hs_hue(c: vec3<f32>) -> f32 {
    let mx = max(c.r, max(c.g, c.b));
    let d = mx - min(c.r, min(c.g, c.b));
    if d <= 1e-6 { return 0.0; }
    var h: f32;
    if mx == c.r {
        h = (c.g - c.b) / d;
        if h < 0.0 { h = h + 6.0; }
    } else if mx == c.g {
        h = (c.b - c.r) / d + 2.0;
    } else {
        h = (c.r - c.g) / d + 4.0;
    }
    return h / 6.0;
}

fn hs_degrees(x: f32) -> f32 {
    return x - 360.0 * floor(x / 360.0);
}

// The weight of hue `h` (degrees) in range `p`: 1 between the inner points,
// linear over the falloff.
fn hs_weight(h: f32, p: vec4<f32>) -> f32 {
    let from_inner = hs_degrees(h - p.y);
    if from_inner <= hs_degrees(p.z - p.y) { return 1.0; }
    let rise = hs_degrees(h - p.x);
    let rise_span = hs_degrees(p.y - p.x);
    if rise <= rise_span {
        return clamp(rise / max(rise_span, 1.0), 0.0, 1.0);
    }
    let fall = hs_degrees(p.w - h);
    let fall_span = hs_degrees(p.w - p.z);
    if fall <= fall_span {
        return clamp(fall / max(fall_span, 1.0), 0.0, 1.0);
    }
    return 0.0;
}

fn hs_lightness(c: vec3<f32>, l: f32) -> vec3<f32> {
    if l < 0.0 { return c * (1.0 + l); }
    return c * (1.0 - l) + vec3<f32>(l);
}

@compute @workgroup_size(8,8)
fn hue_saturation(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= textureDimensions(dst)) { return; }
    let c = textureLoad(src, vec2<i32>(id.xy) + u.origin, 0);
    var rgb = select(vec3<f32>(0.0), c.rgb / max(c.a, 1e-12), c.a > 0.0);
    if u.colorize != 0u {
        let mx = max(rgb.r, max(rgb.g, rgb.b));
        let mn = min(rgb.r, min(rgb.g, rgb.b));
        let l = hs_lightness(vec3<f32>(clamp(0.5 * (mx + mn), 0.0, 1.0)), u.tint.z).x;
        let ch = (1.0 - abs(2.0 * l - 1.0)) * u.tint.y;
        rgb = (hs_hue_to_rgb(fract(u.tint.x)) - 0.5) * ch + l;
    } else {
        let h = hs_hue(rgb);
        var turns = u.master.x;
        var light = 0.0;
        var gain = 1.0;
        for (var i = 0u; i < 6u; i = i + 1u) {
            // AE measures the hue on a 0..359 scale.
            let w = hs_weight(h * 359.0, u.ranges[i].points);
            turns = turns + w * u.ranges[i].values.x;
            gain = gain + w * u.ranges[i].values.y;
            light = light + w * u.ranges[i].values.z;
        }
        var mx = max(rgb.r, max(rgb.g, rgb.b));
        var mn = min(rgb.r, min(rgb.g, rgb.b));
        // An HSL hue rotation keeps the channel minimum and maximum.
        if turns != 0.0 && mx - mn > 1e-6 {
            rgb = vec3<f32>(mn) + (mx - mn) * hs_hue_to_rgb(fract(h + turns));
        }
        rgb = hs_lightness(rgb, u.master.z);
        mx = max(rgb.r, max(rgb.g, rgb.b));
        mn = min(rgb.r, min(rgb.g, rgb.b));
        if light > 0.0 {
            rgb = rgb + (vec3<f32>(mx) - rgb) * light;
        } else if light < 0.0 {
            rgb = rgb + (rgb - vec3<f32>(mn)) * light;
        }
        var k = u.master.y * gain;
        if k != 1.0 {
            mx = max(rgb.r, max(rgb.g, rgb.b));
            mn = min(rgb.r, min(rgb.g, rgb.b));
            let mid = 0.5 * (mn + mx);
            if k > 1.0 && u.store != 1u {
                k = max(1.0, min(k, max(min(mid, 1.0 - mid), 0.0) / max(mx - mn, 1e-4) * 2.0));
            }
            rgb = vec3<f32>(mid) + (rgb - vec3<f32>(mid)) * k;
        }
    }
    textureStore(dst, vec2<i32>(id.xy), fx_stored(vec4<f32>(rgb * c.a, c.a), u.store));
}
