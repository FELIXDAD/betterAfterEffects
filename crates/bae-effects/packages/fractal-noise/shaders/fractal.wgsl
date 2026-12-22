// Evolution moves every lattice point through a sequence of independent
// values, blended linearly, each point at its own phase: AE's picture changes
// at a steady rate and decorrelates like value noise with a new value every
// 130 degrees (measured: correlation 0.94 at 30, 0.51 at 90, 0 at 180).
// `period` > 0 wraps the sequence (Cycle Evolution): a continuous seam,
// including for negative revolutions.
struct Evolution {
    seed: u32,
    phase: f32,
    period: i32,
}

// AE's lattice values (measured): spread over [0, 1] with sd 0.232 and
// kurtosis 2.0, as 0.5 + 0.40 (u1 + 0.3 u2) of two uniforms on [-1, 1].
fn plane_value(seed: u32, plane: i32, cell: vec2<i32>) -> f32 {
    let s = seed + bitcast<u32>(plane) * 0x9e3779b9u;
    return 2.0 * bae_hash(s, cell) - 1.0 + 0.3 * (2.0 * bae_hash(s ^ 0xa341316cu, cell) - 1.0);
}

fn lattice(cell: vec2<i32>, e: Evolution) -> f32 {
    let z = e.phase + bae_hash(e.seed ^ 0x68e31da4u, cell);
    let k = floor(z);
    let w = z - k;
    var a = i32(k);
    var b = a + 1;
    if e.period > 0 {
        a = ((a % e.period) + e.period) % e.period;
        b = (a + 1) % e.period;
    }
    let norm = inverseSqrt(w * w + (1.0 - w) * (1.0 - w));
    return saturate(0.5 + 0.40 * mix(plane_value(e.seed, a, cell), plane_value(e.seed, b, cell), w) * norm);
}

// Uniform cubic B-spline weights at t.
fn bspline(t: f32) -> vec4<f32> {
    let t2 = t * t;
    let t3 = t2 * t;
    return vec4<f32>(1.0 - 3.0 * t + 3.0 * t2 - t3, 4.0 - 6.0 * t2 + 3.0 * t3, 1.0 + 3.0 * t + 3.0 * t2 - 3.0 * t3, t3) / 6.0;
}

fn value_noise(q: vec2<f32>, footprint: vec2<f32>, e: Evolution) -> f32 {
    if params.noise_type == 1u {
        let cell = vec2<i32>(floor(q));
        let offset = fract(q) - 0.5;
        let neighbor = vec2<i32>(sign(offset));
        let weight = saturate(0.5 - (0.5 - abs(offset)) / max(footprint, vec2<f32>(1e-6)));
        // Block noise only crosses a cell edge inside its filter footprint.
        let value = lattice(cell,e);
        if all(weight == vec2<f32>(0.0)) { return value; }
        let a = mix(value, lattice(cell+vec2<i32>(neighbor.x,0),e), weight.x);
        let b = mix(lattice(cell+vec2<i32>(0,neighbor.y),e), lattice(cell+neighbor,e), weight.x);
        return mix(a,b,weight.y);
    }
    let uv = q - 0.5;
    let cell = vec2<i32>(floor(uv));
    var w = fract(uv);
    if params.noise_type == 4u {
        // AE's Spline: a cubic B-spline of the lattice, contrast 1.3 about 0.5.
        let wx = bspline(w.x);
        let wy = bspline(w.y);
        var s = 0.0;
        for (var j = 0; j < 4; j++) {
            let row = cell + vec2<i32>(-1, j - 1);
            let v = vec4<f32>(lattice(row, e), lattice(row + vec2<i32>(1, 0), e),
                lattice(row + vec2<i32>(2, 0), e), lattice(row + vec2<i32>(3, 0), e));
            s += wy[j] * dot(wx, v);
        }
        return 0.5 + 1.3 * (s - 0.5);
    }
    if params.noise_type == 3u { w = w * w * (3.0 - 2.0 * w); }
    return mix(mix(lattice(cell, e), lattice(cell + vec2<i32>(1,0), e), w.x),
               mix(lattice(cell + vec2<i32>(0,1), e), lattice(cell + vec2<i32>(1,1), e), w.x), w.y);
}

// ---- Fractal types (AE 26.2, measured on 32-bpc renders) ---------------------
//
// Each octave maps its noise n to a value; octaves after the first weigh
// Sub Influence^i (the last one its fractional part) and combine by a sum
// (Basic and most others), a screen (Turbulent, Smeary, Swirly) or a maximum
// (Max). Sum: ctr + (f0 - ctr + g sum_i w_i (f_i - ctr)) / (1 + k sum_i w_i).
// Screen and maximum weigh octave i >= 1 by 0.95^i w_i (the sum by g 0.95^(i-1)).
// Cloudy, Terrain, Subscale, Small Bumps, Strings and Threads are matched in
// statistics only (histogram, mean, contrast per complexity): a measured map
// of n plus finer noise for the variation that does not follow n. Its scale
// and Terrain's offset follow AE's correlation over 1–16 px (12-20,
// fractal_noise_statistics_match_ae): Strings at 1.35x, Terrain coarser.

const COMBINE_SUM: u32 = 0u;
const COMBINE_SCREEN: u32 = 1u;
const COMBINE_MAX: u32 = 2u;

fn combine_mode(t: u32) -> u32 {
    switch t {
        case 3u, 4u, 5u, 12u, 13u: { return COMBINE_SCREEN; }
        case 11u: { return COMBINE_MAX; }
        default: { return COMBINE_SUM; }
    }
}

// (ctr, g, k) of the sum.
fn sum_params(t: u32) -> vec3<f32> {
    switch t {
        case 14u: { return vec3<f32>(0.535, 0.90, 0.425); }
        case 15u: { return vec3<f32>(0.208, 1.005, 0.575); }
        case 16u: { return vec3<f32>(3.167, 1.005, 0.575); }
        case 17u: { return vec3<f32>(0.515, 0.79, 0.40); }
        case 18u: { return vec3<f32>(0.584, 0.51, 0.085); }
        case 19u: { return vec3<f32>(0.76, 0.52, -0.055); }
        case 20u: { return vec3<f32>(-0.032, 0.72, 0.375); }
        default: { return vec3<f32>(0.5, 0.95, 0.474); }
    }
}

// Measured value at n = 0, 0.05, .. 1 of the statistics-only types, and the
// weight of their finer noise.
fn table_value(t: u32, n: f32) -> vec2<f32> {
    var tab: array<f32, 21>;
    var extra = 0.0;
    switch t {
        case 15u: {
            tab = array<f32, 21>(1.005, 0.933, 0.880, 0.823, 0.777, 0.727, 0.663, 0.615, 0.561, 0.511, 0.465, 0.508, 0.566, 0.617, 0.673, 0.731, 0.778, 0.830, 0.887, 0.935, 0.984);
            extra = 0.655;
        }
        case 16u: {
            tab = array<f32, 21>(0.039, 0.269, 0.479, 0.707, 0.893, 1.090, 1.346, 1.539, 1.756, 1.955, 2.140, 1.968, 1.737, 1.530, 1.308, 1.077, 0.886, 0.677, 0.452, 0.258, 0.065);
            extra = 2.619;
        }
        case 17u: {
            tab = array<f32, 21>(0.309, 0.232, 0.228, 0.255, 0.295, 0.328, 0.365, 0.406, 0.441, 0.473, 0.504, 0.538, 0.569, 0.600, 0.630, 0.670, 0.700, 0.730, 0.758, 0.787, 0.815);
            extra = 0.556;
        }
        case 18u: {
            tab = array<f32, 21>(0.648, 0.586, 0.578, 0.527, 0.500, 0.478, 0.449, 0.425, 0.396, 0.360, 0.343, 0.375, 0.400, 0.417, 0.447, 0.487, 0.506, 0.537, 0.581, 0.629, 0.677);
            extra = 0.96;
        }
        case 19u: {
            tab = array<f32, 21>(0.748, 0.717, 0.620, 0.578, 0.604, 0.617, 0.661, 0.688, 0.697, 0.711, 0.728, 0.701, 0.687, 0.648, 0.636, 0.619, 0.571, 0.573, 0.581, 0.487, 0.393);
            extra = 1.349;
        }
        default: {
            tab = array<f32, 21>(0.202, 0.197, 0.215, 0.184, 0.187, 0.186, 0.223, 0.261, 0.247, 0.250, 0.230, 0.223, 0.224, 0.225, 0.224, 0.214, 0.199, 0.187, 0.156, 0.125, 0.093);
            extra = 0.791;
        }
    }
    let x = saturate(n) * 20.0;
    let i = min(u32(x), 19u);
    return vec2<f32>(mix(tab[i], tab[i + 1u], x - f32(i)), extra);
}

// An octave's noise and its value for fractal type `t`.
fn octave(q: vec2<f32>, footprint: vec2<f32>, e: Evolution, t: u32) -> vec2<f32> {
    var p = q;
    if t == 12u || t == 13u {
        // Smeary smears along x, Swirly swirls: the lookup moves by more noise.
        let a = value_noise(q + vec2<f32>(41.3, 17.9), footprint, e);
        p += select(0.35 * vec2<f32>(cos(6.2831853 * a), sin(6.2831853 * a)), vec2<f32>(0.6 * (a - 0.5), 0.0), t == 12u);
    }
    let n = value_noise(p, footprint, e);
    let r = abs(2.0 * n - 1.0);
    switch t {
        case 3u: { return vec2<f32>(n, r * r); }
        case 4u: { return vec2<f32>(n, r * r * (3.0 - 2.0 * r)); }
        case 5u, 12u: { return vec2<f32>(n, 2.0 * r / (1.0 + r)); }
        case 11u, 13u: { return vec2<f32>(n, r); }
        case 14u: { return vec2<f32>(n, 0.25 + 0.5 * smoothstep(0.44, 0.56, n)); }
        case 15u, 16u, 17u, 18u, 19u, 20u: {
            // Subscale and Threads vary at a finer scale, the others at the octave's.
            let finer = t == 17u || t == 20u;
            let k = select(select(select(1.0, 0.5, t == 16u), 1.35, t == 19u), 1.786, finer);
            let x = value_noise(q * k + vec2<f32>(23.1, 7.7), footprint * k, e);
            let m = table_value(t, n);
            return vec2<f32>(n, m.x + select(1.0, 0.85, t == 16u) * m.y * (x - 0.5));
        }
        default: { return vec2<f32>(n, n); }
    }
}

fn contrast_pivot(t: u32) -> f32 {
    switch t {
        case 3u, 4u, 5u, 11u, 13u, 15u, 16u, 20u: { return 0.0; }
        case 12u, 18u, 19u: { return 1.0; }
        default: { return 0.5; }
    }
}

fn rotate_point(p: vec2<f32>, degrees: f32) -> vec2<f32> {
    let a = radians(-degrees);
    return vec2<f32>(cos(a)*p.x - sin(a)*p.y, sin(a)*p.x + cos(a)*p.y);
}

fn render_fractal(c: vec4<f32>, px: BaePixel, e:Evolution, sub_offset_px:vec2f, sub_rotation:f32, centered:bool, turbulence:f32, fast:bool) -> vec4<f32> {
    let size = (2.0/3.0) * select(vec2<f32>(params.scale_width, params.scale_height), vec2<f32>(params.scale), params.uniform_scaling != 0u);
    let origin = bae_to_layer(params.offset_turbulence);
    let sub_offset = sub_offset_px / size;
    var q = rotate_point(px.layer_pos - origin, params.rotation) / size;
    // Block probes at scale 100 and 5 have the same subcell origin across seeds.
    q += vec2<f32>(0.663, 0.768);
    var footprint = 1.0 / (size * frame.downsample);
    let t = params.fractal_type;
    let combine = combine_mode(t);
    let sp = sum_params(t);
    let g = select(0.95, sp.y, combine == COMBINE_SUM);
    var weight = 1.0;
    var sum = 0.0;
    var weights = 0.0;
    var screen = 1.0;
    var peak = 0.0;
    for (var i = 0; f32(i) < params.complexity && i < 20; i++) {
        if fast && i>0 && all(footprint>=vec2f(1.)) {break;}
        let o = octave(q, footprint, e, t);
        let n = o.x;
        if fast {q += (n-0.5)*turbulence*vec2f(1.,-1.);}
        if t == 7u || t == 8u || t == 9u { q += vec2<f32>(n - 0.5, 0.5 - n) * (0.5 * f32(t - 6u)); }
        let part = weight * min(1.0, params.complexity - f32(i));
        let w = select(g * pow(0.95, f32(i - 1)) * part, part, i == 0);
        sum += w * (o.y - sp.x);
        if i > 0 { weights += part; }
        screen *= 1.0 - w * o.y;
        peak = max(peak, w * o.y);
        // Rescale the accumulator before increasing amplitudes overflow.
        if weight > 1e15 { sum *= 1e-15; weights *= 1e-15; weight *= 1e-15; }
        weight *= params.sub_influence * 0.01;
        footprint *= 100.0 / params.sub_scaling;
        q = rotate_point(q - sub_offset, sub_rotation) * (100.0 / params.sub_scaling);
        if !centered { q += vec2<f32>(19.0, 37.0); }
        if params.perspective_offset != 0u { q += origin / size * (100.0 / params.sub_scaling - 1.0); }
    }
    var v = sp.x + sum / (1.0 + sp.z * weights) + select(0.0, -0.095, t == 16u);
    if combine == COMBINE_SCREEN { v = 1.0 - screen; }
    if combine == COMBINE_MAX { v = peak; }
    v = select(v, 1.0-v, params.invert != 0u);
    // Contrast scales about a level that depends on the type (AE 26.2.1,
    // measured pixel by pixel at 100 and 200 %): 0 for the turbulent ones,
    // 1 for Smeary, Small Bumps and Strings, 0.5 for the rest. Brightness adds.
    v = (v - contrast_pivot(t)) * params.contrast * 0.01 + contrast_pivot(t) + params.brightness * 0.01;
    switch params.overflow {
        case 1u: { v = saturate(v); }
        case 2u: { let x = 2.0 * (v - 0.5); v = 0.5 + 0.5 * x / (1.0 + abs(x)); }
        case 3u: { v = 1.0 - abs(2.0*fract(v*0.5) - 1.0); }
        default: {}
    }
    let mode = select(params.blending_mode, 22u, params.blending_mode == 21u);
    return c.a * generated_blend(vec4<f32>(bae_unpremultiply(c).rgb, 1.0), vec3<f32>(v), params.opacity * 0.01, mode);
}
