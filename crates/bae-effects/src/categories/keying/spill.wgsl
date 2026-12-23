// Advanced Spill Suppressor. Standard, as AE 26.2.1: green comes down to the mean of
// red and blue, or blue to that of red and green where the layer has at least as
// much blue as green (its mean colour is in map_a).
fn standard(rgb: vec3f) -> vec3f {
    let all = fx_load(map_a, u.images[1], vec2i(0), true).rgb;
    if all.g > all.b { return vec3f(rgb.r, min(rgb.g, 0.5 * (rgb.r + rgb.b)), rgb.b); }
    return vec3f(rgb.rg, min(rgb.b, 0.5 * (rgb.r + rgb.g)));
}

// Ultra, as AE 26.2.1 in every depth. The luminance (Rec. 709) stays. What is left
// of a colour over it, without its grey, is a point in a plane; how far that is
// from the key's own, which is 1 from grey, says all. Up to Tolerance only the way
// along the key counts, and more saturated is no farther. Near the key it goes to
// grey (Desaturate), and up to a reach (Spill Range) it is pushed away from the key
// (Spill Color Correction). Luma Correction is for translucent pixels: brighter than
// the key they become brighter, darker ones darker.
fn ultra(rgb: vec3f, alpha: f32) -> vec3f {
    let weights = vec3f(0.2126, 0.7152, 0.0722);
    // (Eight bits; halves go up.)
    let key = floor(saturate(u.values[3].rgb) * 255.0 + 0.501) / 255.0;
    let luma = dot(rgb, weights);
    let key_luma = dot(key, weights);
    let hue = key / max(key_luma, 1e-6);
    let to_key = hue - dot(hue, vec3f(1.0 / 3.0));
    let size = dot(to_key, to_key);
    // Greys have no spill, and nothing over white is touched.
    let over = max(rgb.r, max(rgb.g, rgb.b)) > 1.001;
    if size < 1e-6 || luma <= 0.0 || over { return rgb; }
    let part = rgb / luma;
    let point = part - dot(part, vec3f(1.0 / 3.0));
    let short = max(1.0 - dot(point, to_key) / size, 0.0);
    let far = mix(length(point - to_key) / sqrt(size), short, value(4u) * 0.01);
    let desaturate = value(5u) * 0.01;
    let fall = select(2.0 * (1.0 - desaturate), 0.5 / max(desaturate, 1e-5), desaturate <= 0.5);
    let range = value(6u) * 0.01;
    let reach = select(1.0 / (1.2 - 0.4 * range), 0.8 + 0.4 * range, range <= 0.5);
    let keep = min(far * fall, 1.0);
    let push = max(reach - far, 0.0) * min(fall, 1.0 / max(far, 1e-5)) * value(7u) * 0.02;
    let chroma = rgb - luma;
    let thin = 1.0 / max(alpha, 1e-5) - 1.0;
    let light = max(1.0 + value(8u) * 0.02 * thin * (1.0 - key_luma / luma), 0.0);
    return saturate((luma + keep * chroma + push * (chroma - luma * (hue - 1.0))) * light);
}

fn evaluate(p: vec2f) -> vec4f {
    let c = fx_sample(input_tex, u.images[0], p, true);
    var rgb = c.rgb;
    if value(1u) == 2.0 { rgb = ultra(rgb, c.a); } else { rgb = standard(rgb); }
    return output(mix(c.rgb, rgb, value(200u)), c.a);
}
