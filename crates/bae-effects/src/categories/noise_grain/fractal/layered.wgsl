// Fractal Noise's types of two noises.

// Cloudy, Terrain, Subscale, Small Bumps, Strings and Threads. With a = |2n - 1|
// of an octave's noise n and w its weight, each has one more lookup for the whole
// pixel: f, the same smooth noise whatever the Noise Type, or m, another lattice's
// noise. (AE 26.2.1: 16-bit renders at complexity 1 and 2 and Sub Influence 30
// and 70 fit all of it to rounding, 1e-4; Threads 5e-4, its Block in statistics.)
fn layered(pixel: vec2<f32>) -> f32 {
    let smooth_one = u.kind <= 17u;
    var other = 0.0;
    var v = 1.0;
    if u.kind == 17u || u.kind == 20u { v = 0.0; }
    for (var i = 0u; i < u.octaves; i++) {
        let o = u.octave[i];
        let q = o.matrix.xy * pixel.x + o.matrix.zw * pixel.y + o.origin;
        if i == 0u && u.kind != 20u {
            let p = q * u.finer.y + u.second;
            if smooth_one { other = spline_at(p, u.extra); }
            else { other = noise_at(p, o.footprint * u.finer.y, u.extra, 0u); }
            if u.kind == 18u { v = other; }
        }
        let w = o.weight;
        switch u.kind {
            case 17u: { v += w * subscaled(q, other, i); }
            case 20u: { v += w * u.slope * slope_at(q, o.footprint, o.grids.xy); }
            default: {
                let a = abs(2.0 * noise_at(q, o.footprint, o.grids.xy, i) - 1.0);
                if u.kind == 18u { v += w * (2.0 * a - 1.0) * v * (1.0 - v); }
                else if u.kind == 19u { v *= 1.0 + w * a; }
                else { v *= 1.0 - w * a; }
            }
        }
    }
    switch u.kind {
        case 15u: { return 1.0 - (1.0 - other) * v; }
        case 16u: { return 4.0 * (1.0 - other) * v; }
        case 19u: { return 1.0 - abs(2.0 * other - 1.0) * v; }
        default: { return v; }
    }
}

// Subscale: the noise finer by a power of two that rises with f's distance from
// the middle.
fn subscaled(q: vec2<f32>, f: f32, i: u32) -> f32 {
    let far = 2.0 * f - 1.0;
    let level = min(4.0 * far * far, 4.0);
    let k = u32(level);
    return mix(finer_noise(q, k, i), finer_noise(q, k + 1u, i), level - f32(k));
}

fn finer_noise(q: vec2<f32>, k: u32, i: u32) -> f32 {
    // About a lattice point; each its own part of the lattice.
    let by = f32(1u << k);
    let p = (q - 0.5) * by + 0.5 + 131.0 * f32(k);
    var grid = vec2<i32>(0);
    if k == 0u { grid = u.octave[i].grids.xy; }
    if k == 1u { grid = u.octave[i].grids.zw; }
    return noise_at(p, u.octave[i].footprint * by, grid, i);
}

// Threads: the larger of the noise's slopes along x and y, a cell.
fn slope_at(q: vec2<f32>, footprint: vec2<f32>, grid: vec2<i32>) -> f32 {
    let noise_type = select(LOOKUP, u.noise_type, LOOKUP == 0u);
    if noise_type == 1u { return block_at(q, footprint, grid, true); }
    let uv = q - 0.5;
    let cell = vec2<i32>(floor(uv));
    var w = fract(uv);
    if noise_type == 4u {
        let wx = bspline(w.x);
        let wy = bspline(w.y);
        return max(abs(spline(cell, bspline_slope(w.x), wy, grid, 0.0)), abs(spline(cell, wx, bspline_slope(w.y), grid, 0.0)));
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
