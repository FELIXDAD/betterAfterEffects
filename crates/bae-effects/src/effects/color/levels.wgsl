// Levels as AE 26.2 (see levels.rs): Red, Green and Blue's settings, then
// RGB's, then Alpha's on the alpha. Straight colour.
struct Channel {
    // Input black, input white, gamma, output black.
    a: vec4<f32>,
    // Output white.
    b: vec4<f32>,
}
struct Levels {
    origin: vec2<i32>,
    clip_black: u32,
    clip_white: u32, // 2: 8 and 16 bpc, which hold nothing above white.
    // RGB, Red, Green, Blue, Alpha.
    channels: array<Channel, 5>,
}
@group(0) @binding(0) var<uniform> u: Levels;
@group(0) @binding(1) var dst: texture_storage_2d<WORKING_FORMAT,write>;
@group(0) @binding(2) var src: texture_2d<f32>;

fn levels_map(x: f32, ch: Channel) -> f32 {
    let ib = ch.a.x;
    let iw = ch.a.y;
    let ob = ch.a.w;
    let ow = ch.b.x;
    var t: f32;
    if iw == ib {
        t = select(0.0, 1.0, x >= ib);
    } else {
        t = (x - ib) / (iw - ib);
    }
    // Mirrored below input black (AE: with clipping off, values below input
    // black keep falling instead of stopping at output black).
    t = sign(t) * pow(abs(t), 1.0 / max(ch.a.z, 1e-4));
    var y = ob + (ow - ob) * t;
    // Interpolate inverted highlights from the nearer end to limit rounding
    // error around 8-bit half steps.
    if ob > ow && t > 0.5 {
        y = ow + (ob - ow) * (1.0 - t);
    }
    if u.clip_black != 0u {
        y = max(y, min(ob, ow));
    }
    if (u.clip_white & 1u) != 0u {
        y = min(y, max(ob, ow));
    }
    return y;
}

@compute @workgroup_size(8,8)
fn levels(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= textureDimensions(dst)) { return; }
    let c = textureLoad(src, vec2<i32>(id.xy) + u.origin, 0);
    var s = select(vec3<f32>(0.0), c.rgb / max(c.a, 1e-12), c.a > 0.0);
    s = vec3<f32>(
        levels_map(levels_map(s.r, u.channels[1]), u.channels[0]),
        levels_map(levels_map(s.g, u.channels[2]), u.channels[0]),
        levels_map(levels_map(s.b, u.channels[3]), u.channels[0]),
    );
    if (u.clip_white & 2u) != 0u { s = saturate(s); }
    // Alpha: transparent pixels can become visible, with the colour levels
    // of black.
    let a = clamp(levels_map(c.a, u.channels[4]), 0.0, 1.0);
    // (Without clipping a low gamma makes black infinite, and times 0 NaN.)
    let rgb = select(vec3<f32>(0.0), s * a, a > 0.0);
    textureStore(dst, vec2<i32>(id.xy), vec4<f32>(rgb, a));
}
