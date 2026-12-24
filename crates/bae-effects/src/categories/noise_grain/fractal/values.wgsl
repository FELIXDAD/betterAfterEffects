// Fractal Noise's noise: the lattice's values, interpolated.
@group(0) @binding(2) var<storage, read> values: array<f32>;

fn value(cell: vec2<i32>, grid: vec2<i32>) -> f32 {
    if STORED { return values[grid.x + cell.y * grid.y + cell.x]; }
    return lattice(cell, u.evolution);
}

// The values at `cell` and its neighbours to the right, below, and both.
fn corners(cell: vec2<i32>, grid: vec2<i32>) -> vec4<f32> {
    return vec4<f32>(value(cell, grid), value(cell + vec2<i32>(1, 0), grid),
        value(cell + vec2<i32>(0, 1), grid), value(cell + vec2<i32>(1, 1), grid));
}

fn block_at(q: vec2<f32>, footprint: vec2<f32>, grid: vec2<i32>) -> f32 {
    let cell = vec2<i32>(floor(q));
    let offset = fract(q) - 0.5;
    let neighbor = vec2<i32>(sign(offset));
    let weight = saturate(0.5 - (0.5 - abs(offset)) / max(footprint, vec2<f32>(1e-6)));
    // Block noise only crosses a cell edge inside its filter footprint.
    let here = value(cell, grid);
    if all(weight == vec2<f32>(0.0)) { return here; }
    let a = mix(here, value(cell + vec2<i32>(neighbor.x, 0), grid), weight.x);
    let b = mix(value(cell + vec2<i32>(0, neighbor.y), grid), value(cell + neighbor, grid), weight.x);
    return mix(a, b, weight.y);
}

// AE's Spline: a cubic B-spline of the lattice along x and y.
fn spline_at(q: vec2<f32>, grid: vec2<i32>) -> f32 {
    let uv = q - 0.5;
    let cell = vec2<i32>(floor(uv));
    let w = fract(uv);
    let wx = bspline(w.x);
    let wy = bspline(w.y);
    var s = 0.0;
    for (var j = 0; j < 4; j += 2) {
        let left = corners(cell + vec2<i32>(-1, j - 1), grid);
        let right = corners(cell + vec2<i32>(1, j - 1), grid);
        s += wy[j] * dot(wx, vec4<f32>(left.xy, right.xy)) + wy[j + 1] * dot(wx, vec4<f32>(left.zw, right.zw));
    }
    return 0.5 + SPLINE_CONTRAST * SPLINE_CONTRAST * (s - 0.5);
}

fn noise_at(q: vec2<f32>, footprint: vec2<f32>, grid: vec2<i32>, i: u32) -> f32 {
    let noise_type = select(LOOKUP, u.noise_type, LOOKUP == 0u);
    if noise_type == 1u { return block_at(q, footprint, grid); }
    if noise_type == 4u { return spline_at(q, grid); }
    let uv = q - 0.5;
    let cell = vec2<i32>(floor(uv));
    var w = fract(uv);
    if u.noise_type == 3u { w = w * w * (3.0 - 2.0 * w); }
    let v = corners(cell, grid);
    return mix(mix(v.x, v.y, w.x), mix(v.z, v.w, w.x), w.y);
}
