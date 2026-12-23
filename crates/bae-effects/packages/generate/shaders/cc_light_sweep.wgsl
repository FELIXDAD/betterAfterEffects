// Edge light (AE 26.2): alpha minus its mean over a 2T x 2T square shifted
// T toward the light, doubled. A hard edge facing the light is lit 2T deep,
// one facing away not at all, corners less than two edges; soft alpha ramps
// light by how much they bend. Pixels centred on integers, each covering a
// unit square, so a fractional window takes part of its end pixels.

fn ls_overlap(j: i32, lo: f32, hi: f32) -> f32 {
    return max(min(hi, f32(j) + 0.5) - max(lo, f32(j) - 0.5), 0.0);
}

fn ls_light_dir() -> vec2f {
    let a = radians(params.direction);
    return vec2f(sin(a), -cos(a));
}

// Pass 1: alpha summed along x over [x + T u.x - T, x + T u.x + T], / 2T.
@compute @workgroup_size(8, 8)
fn cc_light_sweep_box(@builtin(global_invocation_id) id: vec3u) {
    let p = bae_target_pixel(id);
    if !bae_in_target(p) { return; }
    let t = bae_scale(params.edge_thickness);
    if t <= 0.0 { bae_store(p, vec4f(0.0)); return; }
    let c = t * ls_light_dir().x;
    let lo = c - t;
    let hi = c + t;
    var sum = 0.0;
    for (var j = i32(floor(lo)); j <= i32(ceil(hi)); j++) {
        sum += ls_overlap(j, lo, hi) * bae_load_input(p + vec2i(j, 0)).a;
    }
    bae_store(p, vec4f(sum / (2.0 * t), 0.0, 0.0, 0.0));
}

@compute @workgroup_size(8, 8)
fn cc_light_sweep(@builtin(global_invocation_id) id: vec3u) {
    let p = bae_target_pixel(id);
    if !bae_in_target(p) { return; }
    let pos = vec2f(p) + 0.5;
    let src = bae_premultiply(bae_input_straight(bae_load_input(p)));
    let a = radians(params.direction);
    let normal = vec2f(cos(a), sin(a));
    // AE 26.2: the band fades over twice Width on each side of the line
    // through Center (pixel centres measured from Center + 0.5): Linear t,
    // Smooth smoothstep(t), Sharp t².
    let t = saturate(1.0 - abs(dot(pos - params.center - 0.5, normal)) / max(bae_scale(params.width) * 2.0, 0.001));
    var band = t;
    if params.shape == 2u { band = smoothstep(0.0, 1.0, t); }
    if params.shape == 3u { band = t * t; }
    let thick = bae_scale(params.edge_thickness);
    var bend = 0.0;
    if thick > 0.0 {
        let c = thick * ls_light_dir().y;
        let lo = c - thick;
        let hi = c + thick;
        var mean = 0.0;
        for (var j = i32(floor(lo)); j <= i32(ceil(hi)); j++) {
            mean += ls_overlap(j, lo, hi) * bae_load_box(p + vec2i(0, j)).r;
        }
        bend = 2.0 * (src.a - mean / (2.0 * thick));
    }
    // Shadowed sides (bend < 0) eat into the sweep; light never darkens.
    let k = band * max(params.sweep_intensity + params.edge_intensity * bend, 0.0) * 0.01;
    // Light L = k times the layer's alpha, unclamped, in levels (x 255). 8 bpc
    // works in whole levels rounded down, like AE.
    let eight = (frame.flags & (BAE_FRAME_FLOAT | BAE_FRAME_16_BPC)) == 0u;
    let s = src * 255.0;
    var lc = params.light_color.rgb * 255.0;
    var l = k * s.a;
    if eight { lc = round(lc); l = floor(l + 1e-3); }
    var change = vec4f(l * lc, l * (255.0 - s.a)) / 255.0;
    var base = s;
    if params.light_reception == 2u {
        // Composite: the light goes over the layer as a layer of alpha L.
        let w = min(l, 255.0);
        change = vec4f(l * lc - w * s.rgb, w * (255.0 - s.a)) / 255.0;
    }
    if params.light_reception == 3u {
        // Cutout: only the light.
        change = vec4f(l * lc / 255.0, l);
        base = vec4f(0.0);
    }
    if eight { change = floor(change + 1e-3); }
    let result = (base + change) / 255.0;
    bae_store(p, bae_depth_clamp(result));
}
