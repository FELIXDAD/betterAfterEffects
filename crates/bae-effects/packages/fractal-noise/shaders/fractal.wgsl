// Evolution moves every lattice point, at its own phase, along a cubic
// B-spline of independent uniform values one unit of `phase` apart (AE 26.2:
// single Block cells followed over 720 degrees fit it to 8-bit rounding, 0.3
// levels; straight lines, Catmull-Rom and other spacings miss by 1-5).
// `period` > 0 wraps the sequence (Cycle Evolution): a continuous seam,
// including for negative revolutions.
struct Evolution {
    seed: u32,
    phase: f32,
    period: i32,
}

// AE's contrast about 0.5 for each axis it runs a B-spline along: evolution
// here, x and y of the Spline noise below (1.3 for the two together).
const SPLINE_CONTRAST: f32 = 1.14;

// Uniform cubic B-spline weights at t.
fn bspline(t: f32) -> vec4<f32> {
    let t2 = t * t;
    let t3 = t2 * t;
    return vec4<f32>(1.0 - 3.0 * t + 3.0 * t2 - t3, 4.0 - 6.0 * t2 + 3.0 * t3, 1.0 + 3.0 * t + 3.0 * t2 - 3.0 * t3, t3) / 6.0;
}

// bae_hash's last steps for four seeds at once: `v` is each seed mixed with the
// cell.
fn hash_values(v: vec4<u32>) -> vec4<f32> {
    let s = v * 747796405u + 2891336453u;
    let w = ((s >> ((s >> vec4<u32>(28u)) + 4u)) ^ s) * 277803737u;
    return vec4<f32>((w >> vec4<u32>(22u)) ^ w) / 4294967295.0;
}

// A lattice point's value: 0.5 on average, standard deviation 0.228, and a
// little outside [0, 1] at times as in AE (only the output is clamped). The
// turbulent types square or fold it about 0.5, so their mean brightness
// follows from this spread.
fn lattice(cell: vec2<i32>, e: Evolution) -> f32 {
    let z = e.phase + bae_hash(e.seed ^ 0x68e31da4u, cell);
    let k = floor(z);
    // bae_hash(seed + plane * 0x9e3779b9, cell) of four successive planes. In a
    // cycle k is 0 .. period, so two subtractions wrap the four (period >= 2);
    // an integer remainder here doubled the whole effect's time.
    var planes = vec4<i32>(i32(k)) + vec4<i32>(0, 1, 2, 3);
    if e.period > 0 {
        planes -= select(vec4<i32>(0), vec4<i32>(e.period), planes >= vec4<i32>(e.period));
        planes -= select(vec4<i32>(0), vec4<i32>(e.period), planes >= vec4<i32>(e.period));
    }
    let seeds = bitcast<vec4<u32>>(planes) * 0x9e3779b9u;
    let mixed = (bitcast<u32>(cell.x) * 747796405u) ^ (bitcast<u32>(cell.y) * 2891336453u);
    let values = hash_values((seeds + e.seed) ^ vec4<u32>(mixed));
    return 0.5 + SPLINE_CONTRAST * (dot(bspline(z - k), values) - 0.5);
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
        // AE's Spline: a cubic B-spline of the lattice along x and y.
        let wx = bspline(w.x);
        let wy = bspline(w.y);
        var s = 0.0;
        for (var j = 0; j < 4; j++) {
            let row = cell + vec2<i32>(-1, j - 1);
            let v = vec4<f32>(lattice(row, e), lattice(row + vec2<i32>(1, 0), e),
                lattice(row + vec2<i32>(2, 0), e), lattice(row + vec2<i32>(3, 0), e));
            s += wy[j] * dot(wx, v);
        }
        return 0.5 + SPLINE_CONTRAST * SPLINE_CONTRAST * (s - 0.5);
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
// Screen and maximum weigh every octave by w_i itself: 0.701, 0.492, 0.345 and
// 0.243 at Sub Influence 70, read off AE where an octave reaches 1.
// Cloudy, Terrain, Subscale, Small Bumps, Strings and Threads are matched in
// statistics only (histogram, mean, contrast per complexity): a measured map
// of n plus finer noise for the variation that does not follow n. Its scale
// and Terrain's offset follow AE's correlation over 1–16 px (12-20,
// fractal_noise_statistics_match_ae): Strings at 1.35x, Cloudy and Terrain coarser.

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

// (ctr, g, k) of the sum. Basic, Subscale and Threads: read off AE renders of
// one seed at complexity 1 to 6 (weights 1.00, k 0.49-0.495 at every step);
// Rocky likewise. The statistics-only types keep fitted values.
fn sum_params(t: u32) -> vec3<f32> {
    switch t {
        case 14u: { return vec3<f32>(0.5, 0.965, 0.468); }
        case 15u: { return vec3<f32>(0.178, 1.007, 0.620); }
        case 16u: { return vec3<f32>(3.308, 1.005, 0.575); }
        case 18u: { return vec3<f32>(0.579, 0.460, 0.033); }
        case 19u: { return vec3<f32>(0.774, 0.568, -0.062); }
        case 20u: { return vec3<f32>(0.0, 1.0, 0.494); }
        default: { return vec3<f32>(0.5, 1.0, 0.494); }
    }
}

// Measured value at n = 0, 0.05, .. 1 of the statistics-only types, and the
// weight of their finer noise.
fn table_value(t: u32, n: f32) -> vec2<f32> {
    var tab: array<f32, 21>;
    var extra = 0.0;
    switch t {
        case 15u: {
            tab = array<f32, 21>(1.032, 0.960, 0.907, 0.850, 0.804, 0.754, 0.690, 0.642, 0.588, 0.538, 0.492, 0.535, 0.593, 0.644, 0.700, 0.758, 0.805, 0.857, 0.914, 0.962, 1.011);
            extra = 0.642;
        }
        case 16u: {
            tab = array<f32, 21>(0.018, 0.248, 0.458, 0.686, 0.872, 1.069, 1.325, 1.518, 1.735, 1.934, 2.119, 1.947, 1.716, 1.509, 1.287, 1.056, 0.865, 0.656, 0.431, 0.237, 0.044);
            extra = 1.658;
        }
        case 17u: {
            tab = array<f32, 21>(0.304, 0.227, 0.223, 0.250, 0.290, 0.323, 0.360, 0.401, 0.436, 0.468, 0.499, 0.533, 0.564, 0.595, 0.625, 0.665, 0.695, 0.725, 0.753, 0.782, 0.810);
            extra = 0.556;
        }
        case 18u: {
            tab = array<f32, 21>(0.660, 0.598, 0.590, 0.539, 0.512, 0.490, 0.461, 0.437, 0.408, 0.372, 0.355, 0.387, 0.412, 0.429, 0.459, 0.499, 0.518, 0.549, 0.593, 0.641, 0.689);
            extra = 1.0;
        }
        case 19u: {
            tab = array<f32, 21>(0.763, 0.732, 0.635, 0.593, 0.619, 0.632, 0.676, 0.703, 0.712, 0.726, 0.743, 0.716, 0.702, 0.663, 0.651, 0.634, 0.586, 0.588, 0.596, 0.502, 0.408);
            extra = 1.518;
        }
        default: {
            tab = array<f32, 21>(0.189, 0.184, 0.202, 0.171, 0.174, 0.173, 0.210, 0.248, 0.234, 0.237, 0.217, 0.210, 0.211, 0.212, 0.211, 0.201, 0.186, 0.174, 0.143, 0.112, 0.080);
            extra = 0.83;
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
            let k = select(select(select(select(1.0, 0.65, t == 15u), 0.4, t == 16u), 1.35, t == 19u), 1.786, finer);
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
    var cell = max(size.x, size.y);
    let t = params.fractal_type;
    let combine = combine_mode(t);
    let sp = sum_params(t);
    let g = select(1.0, sp.y, combine == COMBINE_SUM);
    var weight = 1.0;
    var sum = 0.0;
    var weights = 0.0;
    var screen = 1.0;
    var peak = 0.0;
    for (var i = 0; f32(i) < params.complexity && i < 20; i++) {
        if fast && i>0 && all(footprint>=vec2f(1.)) {break;}
        // AE fades an octave out as its cells near the pixel: its weight is
        // its scale in percent less 1.25, at most 1 (measured from 16 to 0.4
        // px, equal width and height; the larger side is used here).
        let fade = select(saturate(1.5 * cell - 1.25), 1.0, fast || i == 0);
        if fade == 0.0 && params.sub_scaling <= 100.0 { break; }
        let o = octave(q, footprint, e, t);
        let n = o.x;
        if fast {q += (n-0.5)*turbulence*vec2f(1.,-1.);}
        if t == 7u || t == 8u || t == 9u { q += vec2<f32>(n - 0.5, 0.5 - n) * (0.5 * f32(t - 6u)); }
        let part = weight * min(1.0, params.complexity - f32(i)) * fade;
        let w = select(g * part, part, i == 0);
        sum += w * (o.y - sp.x);
        if i > 0 { weights += part; }
        screen *= 1.0 - w * o.y;
        peak = max(peak, w * o.y);
        // Rescale the accumulator before increasing amplitudes overflow.
        if weight > 1e15 { sum *= 1e-15; weights *= 1e-15; weight *= 1e-15; }
        weight *= params.sub_influence * 0.01;
        footprint *= 100.0 / params.sub_scaling;
        cell *= params.sub_scaling * 0.01;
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
