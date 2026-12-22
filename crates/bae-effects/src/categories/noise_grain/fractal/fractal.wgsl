// Fractal Noise and Turbulent Noise. `mod.rs` works out what each octave is
// (where it is, how much it counts); `lattice.wgsl` has the noise's values.
struct Octave {
    // Render pixels to lattice cells: matrix columns, then the origin.
    matrix: vec4<f32>,
    origin: vec2<f32>,
    // A pixel's size in cells.
    footprint: vec2<f32>,
    // Where the values of its lookups are in `values`: `x + cell.y * y + cell.x`,
    // and the same for the second lookup in zw.
    grids: vec4<i32>,
    weight: f32,
}

struct Fractal {
    image: FxImage,
    rect: vec4<i32>,
    evolution: Evolution,
    noise_type: u32,
    // How octaves combine: 0 a sum, 1 a screen, 2 the maximum.
    combine: u32,
    overflow: u32,
    mode: u32,
    // How far an octave's noise moves the later ones, and one octave's step to
    // the next (matrix columns).
    moves: f32,
    opacity: f32,
    octaves: u32,
    float: u32,
    step: vec4<f32>,
    // Contrast and brightness: `x * value + y`.
    level: vec2<f32>,
    // The second lookup smears the first by up to x along x, y around.
    smear: vec2<f32>,
    // An octave's value from its noise n: with v = clamp(x * n + y, z, w),
    // or its size if `fold.x` is -1, a cubic in v over `1 + fold.y * v`.
    ramp: vec4<f32>,
    cubic: vec4<f32>,
    fold: vec2<f32>,
    // Or from `table`, plus x times the second lookup's noise; what the
    // second lookup's coordinates are scaled by.
    finer: vec2<f32>,
    second: vec2<f32>,
    unused: vec2<f32>,
    table: array<vec4<f32>, 6>,
    octave: array<Octave, 20>,
}

@group(0) @binding(0) var<uniform> u: Fractal;
@group(0) @binding(1) var input_tex: texture_2d<f32>;
@group(0) @binding(2) var<storage, read> values: array<f32>;
@group(0) @binding(3) var output_tex: texture_storage_2d<WORKING_FORMAT, write>;

fn value(cell: vec2<i32>, grid: vec2<i32>) -> f32 {
    if STORED { return values[grid.x + cell.y * grid.y + cell.x]; }
    return lattice(cell, u.evolution);
}

// The values at `cell` and its neighbours to the right, below, and both.
fn corners(cell: vec2<i32>, grid: vec2<i32>) -> vec4<f32> {
    return vec4<f32>(value(cell, grid), value(cell + vec2<i32>(1, 0), grid),
        value(cell + vec2<i32>(0, 1), grid), value(cell + vec2<i32>(1, 1), grid));
}

fn value_noise(q: vec2<f32>, footprint: vec2<f32>, grid: vec2<i32>) -> f32 {
    let noise_type = select(LOOKUP, u.noise_type, LOOKUP == 0u);
    if noise_type == 1u {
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
    let uv = q - 0.5;
    let cell = vec2<i32>(floor(uv));
    var w = fract(uv);
    if noise_type == 4u {
        // AE's Spline: a cubic B-spline of the lattice along x and y.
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
    if u.noise_type == 3u { w = w * w * (3.0 - 2.0 * w); }
    let v = corners(cell, grid);
    return mix(mix(v.x, v.y, w.x), mix(v.z, v.w, w.x), w.y);
}

// ---- Fractal types (AE 26.2, measured on 32-bpc renders) ---------------------
//
// Each octave maps its noise n to a value; octaves after the first weigh
// Sub Influence^i (the last one its fractional part) and combine by a sum
// (Basic and most others), a screen (Turbulent, Smeary, Swirly) or a maximum
// (Max). Sum: ctr + (f0 - ctr + g sum_i w_i (f_i - ctr)) / (1 + k sum_i w_i).
// Screen and maximum weigh every octave by w_i itself: 0.701, 0.492, 0.345 and
// 0.243 at Sub Influence 70, read off AE where an octave reaches 1.
// `mod.rs` has every type's numbers. Cloudy, Terrain, Subscale, Small Bumps,
// Strings and Threads are matched in
// statistics only (histogram, mean, contrast per complexity): a measured map
// of n plus finer noise for the variation that does not follow n. Its scale
// and Terrain's offset follow AE's correlation over 1–16 px (12-20,
// fractal_noise_statistics_match_ae): Strings at 1.35x, Cloudy and Terrain coarser.

// An octave's noise and its value.
fn octave(q: vec2<f32>, i: u32) -> vec2<f32> {
    let footprint = u.octave[i].footprint;
    let grids = u.octave[i].grids;
    var p = q;
    var second = 0.0;
    if TWICE && u.finer.y != 0.0 {
        let k = u.finer.y;
        second = value_noise(q * k + u.second, footprint * k, grids.zw) - 0.5;
        p.x += u.smear.x * second;
        if u.smear.y != 0.0 {
            let turn = 6.2831853 * (second + 0.5);
            p += u.smear.y * vec2<f32>(cos(turn), sin(turn));
        }
    }
    let n = value_noise(p, footprint, grids.xy);
    if TWICE && u.finer.x != 0.0 {
        let x = saturate(n) * 20.0;
        let at = min(u32(x), 19u);
        let to = at + 1u;
        let v = mix(u.table[at / 4u][at % 4u], u.table[to / 4u][to % 4u], x - f32(at));
        return vec2<f32>(n, v + u.finer.x * second);
    }
    var v = clamp(u.ramp.x * n + u.ramp.y, u.ramp.z, u.ramp.w);
    v = max(v, u.fold.x * v);
    let c = u.cubic;
    return vec2<f32>(n, (c.x + v * (c.y + v * (c.z + v * c.w))) / (1.0 + u.fold.y * v));
}

// The noise at a render pixel, before blending.
fn fractal(pixel: vec2<f32>) -> f32 {
    var drift = vec2<f32>(0.0);
    var sum = 0.0;
    var screen = 1.0;
    var peak = 0.0;
    for (var i = 0u; i < u.octaves; i++) {
        let m = u.octave[i].matrix;
        let v = octave(m.xy * pixel.x + m.zw * pixel.y + u.octave[i].origin + drift, i);
        if u.moves != 0.0 {
            drift += (v.x - 0.5) * u.moves * vec2<f32>(1.0, -1.0);
            drift = u.step.xy * drift.x + u.step.zw * drift.y;
        }
        let part = u.octave[i].weight * v.y;
        sum += part;
        screen *= 1.0 - part;
        peak = max(peak, part);
    }
    var v = select(select(peak, 1.0 - screen, u.combine == 1u), sum, u.combine == 0u);
    v = v * u.level.x + u.level.y;
    switch u.overflow {
        case 1u: { v = saturate(v); }
        case 2u: { let x = 2.0 * (v - 0.5); v = 0.5 + 0.5 * x / (1.0 + abs(x)); }
        case 3u: { v = 1.0 - abs(2.0 * fract(v * 0.5) - 1.0); }
        default: {}
    }
    return v;
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = u.rect.xy + vec2<i32>(id.xy);
    if any(p >= u.rect.zw) { return; }
    let pixel = vec2<f32>(p) + 0.5;
    let noise = vec3<f32>(fractal(pixel));
    let c = fx_sample(input_tex, u.image, pixel, true);
    var out = c.a * generated_blend(vec4<f32>(c.rgb, 1.0), noise, u.opacity, u.mode);
    if u.float == 0u {
        let a = saturate(out.a);
        out = vec4<f32>(clamp(out.rgb, vec3<f32>(0.0), vec3<f32>(a)), a);
    }
    textureStore(output_tex, id.xy, out);
}
