// Color Balance is a Levels on each channel (AE 26.2.1, 46 settings on grays and colours
// at 16 bpc): Shadows under 0 raise what becomes black, Highlights over 0 lower what
// becomes white, by a level of 255 each; the rest is a gamma of
// 2^((Midtones + Shadows / 2 + Highlights / 2) / 100), to two decimals.
// Preserve Luminosity takes black from how far Shadows is under the greatest of the
// three, white from how far Highlights is over the least, and the gamma from Midtones
// less the middle between the greatest and the least.

// `u` to the power `p`; where that is steep near black a cubic joins (0, 0) to it, at the
// same place in 8 and 16 bpc, but steeper from black in 8. Fitted for gammas from 1.14 to 4.
fn tone(u: f32, p: f32, eight: bool) -> f32 {
    let q = p - 0.5;
    let joins = 0.125 + q * (0.00174333 + q * (-1.391 + q * (-0.145143
        + q * (2.52714 + q * (2.181 + q * 5.54668)))));
    if p > 0.875 || u >= joins { return pow(u, p); }
    let start = select(0.180165 + q * (-0.131412 + q * (-0.307554 + q * 1.18585)), 1.42 - q, eight);
    let t = u / joins;
    return pow(joins, p) * t * (start + t * (3.0 - 2.0 * start - p + t * (p + start - 2.0)));
}

// In 8 bpc a level, then the gamma's table; else one table of 256 entries, by a line
// between two.
fn balanced(v: f32, black: f32, white: f32, amount: f32) -> f32 {
    let p = 1.0 / (floor(exp2(amount * 0.01) * 100.0 + 0.5) * 0.01);
    let range = max(white - black, 0.001);
    if (frame.flags & (BAE_FRAME_FLOAT | BAE_FRAME_16_BPC)) == 0u {
        let level = floor(clamp((v - black) / range, 0.0, 1.0) * 255.0 + 0.5) / 255.0;
        return floor(tone(level, p, true) * 255.0 + 0.5) / 255.0;
    }
    let entry = floor(min(v * 255.0 + 0.0005, 255.0));
    let level = (vec2f(entry, min(entry + 1.0, 255.0)) / 255.0 - black) / range;
    let u = clamp(level, vec2f(0.0), vec2f(1.0));
    return mix(tone(u.x, p, false), tone(u.y, p, false), max(v * 255.0 - entry, 0.0));
}

fn color_balance(c: vec4f, px: BaePixel) -> vec4f {
    let straight = bae_input_straight(c);
    let rgb = clamp(straight.rgb, vec3f(0.0), vec3f(1.0));
    let shadows = vec3f(params.shadow_red, params.shadow_green, params.shadow_blue);
    let midtones = vec3f(params.midtone_red, params.midtone_green, params.midtone_blue);
    let highlights = vec3f(params.highlight_red, params.highlight_green, params.highlight_blue);
    var black = max(-shadows, vec3f(0.0));
    var white = max(highlights, vec3f(0.0));
    var amount = trunc(shadows * 0.5) + midtones + trunc(highlights * 0.5);
    if params.preserve != 0u {
        black = max(shadows.r, max(shadows.g, shadows.b)) - shadows;
        white = highlights - min(highlights.r, min(highlights.g, highlights.b));
        let most = max(midtones.r, max(midtones.g, midtones.b));
        let least = min(midtones.r, min(midtones.g, midtones.b));
        amount = midtones - trunc((most + least) * 0.5);
    }
    black /= 255.0;
    white = 1.0 - white / 255.0;
    let out = vec3f(
        balanced(rgb.r, black.r, white.r, amount.r),
        balanced(rgb.g, black.g, white.g, amount.g),
        balanced(rgb.b, black.b, white.b, amount.b),
    );
    let a = clamp(straight.a, 0.0, 1.0);
    return vec4f(out * a, a);
}
