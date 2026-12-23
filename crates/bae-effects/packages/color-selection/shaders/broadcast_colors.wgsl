// One of a pixel's signals in 8192ths, as C rounds them.
fn broadcast_sum(level: vec3<f32>, weights: vec3<f32>) -> i32 {
    let parts = vec3<i32>(trunc(8192.0 * weights * level + 0.5));
    return parts.x + parts.y + parts.z;
}

// Whether a colour is too strong to broadcast: "Avoiding overly saturated
// colors" (D. Martindale and A. W. Paeth, Graphics Gems II) in whole numbers
// and on 8-bit levels, with a chroma limit of 53 IRE and squares without their
// last 4 bits. The same pixels as in AE 26.2.1 (393,216 random colours in 8 bpc;
// AE dithers higher depths to 8 bits). A gray far above the limit is not one.
fn broadcast_unsafe(rgb: vec3<f32>, ntsc: bool, ire: f32) -> bool {
    let level = pow(floor(rgb * 255.0 + 0.5) / 255.0, vec3<f32>(1.0 / select(2.8, 2.2, ntsc)));
    let first = select(vec3<f32>(-0.1473, -0.2891, 0.4364), vec3<f32>(0.5959, -0.2741, -0.3218), ntsc);
    let second = select(vec3<f32>(0.6149, -0.5145, -0.1004), vec3<f32>(0.2113, -0.5227, 0.3113), ntsc);
    let luma = broadcast_sum(level, vec3<f32>(0.2989, 0.5866, 0.1144));
    let a = broadcast_sum(level, first);
    let b = broadcast_sum(level, second);
    let setup = select(0.0, 7.5, ntsc);
    let limits = vec2<i32>(trunc(8192.0 * vec2<f32>(ire - setup, 53.0) / (100.0 - setup) + 0.5));
    let left = limits.x - luma;
    let chroma = (a * a + b * b) >> 4u;
    return chroma > ((left * left) >> 4u) || chroma > ((limits.y * limits.y) >> 4u);
}

fn broadcast_colors(c: vec4<f32>, px: BaePixel) -> vec4<f32> {
    let rgb = saturate(bae_unpremultiply(c).rgb);
    let input = vec4<f32>(rgb * c.a, c.a);
    let ntsc = params.broadcast_locale == 1u;
    let gamma = select(2.8, 2.2, ntsc);
    let setup = select(0.0, 7.5, ntsc);
    let signal = pow(rgb, vec3<f32>(1.0 / gamma));
    let luma = dot(signal, vec3<f32>(0.299, 0.587, 0.114));
    let chroma = length((signal.br - luma) * vec2<f32>(0.493, 0.877));
    let peak = (params.maximum_signal_amplitude_ire - setup) / (100.0 - setup);
    let chroma_limit = 53.0 / (100.0 - setup);
    let unsafe_color = broadcast_unsafe(rgb, ntsc, params.maximum_signal_amplitude_ire);
    let mode = params.how_to_make_color_safe;
    if mode >= 4u {
        return select(input, vec4<f32>(0.0), unsafe_color == (mode == 4u));
    }
    if !unsafe_color { return input; }
    var safe: vec3<f32>;
    if mode == 2u {
        let gain = saturate(min(peak - luma, chroma_limit) / max(chroma, 1e-6));
        safe = luma + (signal - luma) * gain;
    } else {
        safe = limit_signal(signal, max((luma + chroma) / peak, chroma / chroma_limit), 1.0);
    }
    return vec4<f32>(pow(saturate(safe), vec3<f32>(gamma)) * c.a, c.a);
}
