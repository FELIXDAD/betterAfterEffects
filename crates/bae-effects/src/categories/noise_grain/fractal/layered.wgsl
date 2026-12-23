// Fractal Noise's types of two noises: Cloudy, Terrain, Subscale, Small Bumps,
// Strings and Threads. With a = |2n - 1| of an octave's noise n and w its weight,
// each has one more lookup for the whole pixel: f, the same smooth noise whatever
// the Noise Type, or m, another lattice's noise. (AE 26.2.1: 16-bit renders at
// complexity 1 and 2 and Sub Influence 30 and 70 fit all of it to rounding, 1e-4;
// Threads 5e-4, its Block in statistics.)
fn layered(pixel: vec2<f32>) -> f32 {
    let first = u.octave[0].matrix.xy * pixel.x + u.octave[0].matrix.zw * pixel.y + u.octave[0].origin;
    let at = first * u.finer.y + u.second;
    if u.kind == 17u {
        if SUBSCALE { return subscale(pixel, spline_at(at, u.extra)); }
        return 0.0;
    }
    if u.kind == 20u {
        var v = 0.0;
        for (var i = 0u; i < u.octaves; i++) {
            let m = u.octave[i].matrix;
            v += u.octave[i].weight * slope_at(m.xy * pixel.x + m.zw * pixel.y + u.octave[i].origin, u.octave[i].grids.xy);
        }
        return u.slope * v;
    }
    var other: f32;
    if u.kind <= 16u { other = spline_at(at, u.extra); }
    else { other = noise_at(at, u.octave[0].footprint, u.extra, 0u); }
    var v = select(1.0, other, u.kind == 18u);
    for (var i = 0u; i < u.octaves; i++) {
        let m = u.octave[i].matrix;
        let q = m.xy * pixel.x + m.zw * pixel.y + u.octave[i].origin;
        let a = abs(2.0 * noise_at(q, u.octave[i].footprint, u.octave[i].grids.xy, i) - 1.0);
        let w = u.octave[i].weight;
        if u.kind == 18u { v += w * (2.0 * a - 1.0) * v * (1.0 - v); }
        else if u.kind == 19u { v *= 1.0 + w * a; }
        else { v *= 1.0 - w * a; }
    }
    if u.kind == 15u { return 1.0 - (1.0 - other) * v; }
    if u.kind == 16u { return 4.0 * (1.0 - other) * v; }
    if u.kind == 19u { return 1.0 - abs(2.0 * other - 1.0) * v; }
    return v;
}

// Threads: the larger of the noise's slopes along x and y, a cell. Block: how much
// a cell differs from the next.
fn slope_at(q: vec2<f32>, grid: vec2<i32>) -> f32 {
    let noise_type = select(LOOKUP, u.noise_type, LOOKUP == 0u);
    if noise_type == 1u {
        let v = corners(vec2<i32>(floor(q)), grid);
        return max(abs(v.y - v.x), abs(v.z - v.x));
    }
    let uv = q - 0.5;
    let cell = vec2<i32>(floor(uv));
    var w = fract(uv);
    if noise_type == 4u {
        let wx = bspline(w.x);
        let wy = bspline(w.y);
        let dx = bspline_slope(w.x);
        let dy = bspline_slope(w.y);
        var s = vec2<f32>(0.0);
        for (var j = 0; j < 4; j += 2) {
            let left = corners(cell + vec2<i32>(-1, j - 1), grid);
            let right = corners(cell + vec2<i32>(1, j - 1), grid);
            let upper = vec4<f32>(left.xy, right.xy);
            let lower = vec4<f32>(left.zw, right.zw);
            s += vec2<f32>(wy[j], dy[j]) * vec2<f32>(dot(dx, upper), dot(wx, upper))
                + vec2<f32>(wy[j + 1], dy[j + 1]) * vec2<f32>(dot(dx, lower), dot(wx, lower));
        }
        return SPLINE_CONTRAST * SPLINE_CONTRAST * max(abs(s.x), abs(s.y));
    }
    var rise = vec2<f32>(1.0);
    if u.noise_type == 3u {
        rise = 6.0 * w * (1.0 - w);
        w = w * w * (3.0 - 2.0 * w);
    }
    let v = corners(cell, grid);
    let slopes = rise * vec2<f32>(mix(v.y - v.x, v.w - v.z, w.y), mix(v.z - v.x, v.w - v.y, w.x));
    return max(abs(slopes.x), abs(slopes.y));
}

// How fast the weights of `bspline` change.
fn bspline_slope(t: f32) -> vec4<f32> {
    return vec4<f32>(-(1.0 - t) * (1.0 - t), t * (3.0 * t - 4.0), 1.0 + t * (2.0 - 3.0 * t), t * t) * 0.5;
}
