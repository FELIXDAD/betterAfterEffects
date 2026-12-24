// Layer coordinates denote pixel edges; texel (0, 0) is centred at (0.5, 0.5).
// One Transform motion-blur sample: its inverse matrix and (opacity, scale
// height, scale width, uniform scale).
struct Blur { inverse: mat3x3<f32>, look: vec4<f32> }
struct Uniforms {
    src: vec4<i32>, dst: vec4<i32>, layer: vec4<f32>,
    bulge_aspect_error: f32, scale: f32, time: f32, store: u32,
    params: array<vec4<f32>, 15>, inverse: mat3x3<f32>,
    blur_count: u32, blur: array<Blur, 16>,
    // Wave Warp's noise over a cycle.
    noise: array<vec4<f32>, 64>,
    // Its place in the cycle, in 1/65536 step: a sample to the right, a sample
    // down, at the first sample. Samples along a pixel's side.
    wave: vec4<i32>,
    // `coarse`: the source averaged over blocks `coarse_block` pixels wide (0:
    // there is none), and the blocks in it.
    coarse_rect: vec4<i32>, coarse_block: f32,
}
@group(0) @binding(0) var<uniform> u: Uniforms;
@group(0) @binding(1) var src: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<WORKING_FORMAT, write>;
@group(0) @binding(3) var coarse: texture_2d<f32>;
const TAU = 6.28318530718;
fn val(i: u32) -> f32 {
    return u.params[i].x;
}

fn pt(i: u32) -> vec2<f32> {
    return u.params[i].xy;
}

fn texel(i: vec2<i32>, wrap: bool) -> vec4<f32> {
    var q = i - u.src.xy;
    let size = u.src.zw - u.src.xy;
    if wrap {
        q = ((q % size) + size) % size;
    }
    if any(q < vec2(0)) || any(q >= size) {
        return vec4(0.);
    }
    return textureLoad(src, q, 0);
}

fn linear(p: vec2<f32>, wrap: bool) -> vec4<f32> {
    let uv = p - 0.5;
    let i = vec2<i32>(floor(uv));
    let f = fract(uv);
    return mix(mix(texel(i, wrap), texel(i + vec2(1, 0), wrap), f.x),
        mix(texel(i + vec2(0, 1), wrap), texel(i + vec2(1, 1), wrap), f.x), f.y);
}
// Integrate the overlap in source space, retaining transparent coverage outside
// the texture in the denominator. A one-pixel footprint reduces to bilinear.
fn box_sample(p: vec2<f32>, footprint: vec2<f32>) -> vec4<f32> {
    let w = max(footprint, vec2(1.));
    if all(w < vec2(1.001)) { return linear(p, false); }
    let lo = max(p - 0.5 * w, vec2<f32>(u.src.xy));
    let hi = min(p + 0.5 * w, vec2<f32>(u.src.zw));
    if any(hi <= lo) { return vec4(0.); }
    // (Whole numbers within the picture: these loops end whatever `p` is.)
    let first = max(vec2<i32>(floor(lo)), u.src.xy);
    let end = min(vec2<i32>(ceil(hi)), u.src.zw);
    var c = vec4(0.);
    for (var y = first.y; y < end.y; y++) {
        let wy = min(hi.y, f32(y) + 1.) - max(lo.y, f32(y));
        for (var x = first.x; x < end.x; x++) {
            let wx = min(hi.x, f32(x) + 1.) - max(lo.x, f32(x));
            c += textureLoad(src, vec2(x, y) - u.src.xy, 0) * wx * wy;
        }
    }
    return c / (w.x * w.y);
}

// Source pixels a side `box_sample` reads itself (distort/mod.rs has it too).
const AVERAGED = 16.;

// `box_sample` of the coarse copy, in its blocks.
fn coarse_sample(p: vec2<f32>, w: vec2<f32>) -> vec4<f32> {
    let lo = max(p - 0.5 * w, vec2<f32>(u.coarse_rect.xy));
    let hi = min(p + 0.5 * w, vec2<f32>(u.coarse_rect.zw));
    // (Whole numbers within the picture: these loops end whatever `p` is.)
    let first = max(vec2<i32>(floor(lo)), u.coarse_rect.xy);
    let end = min(vec2<i32>(ceil(hi)), u.coarse_rect.zw);
    var c = vec4(0.);
    for (var y = first.y; y < end.y; y++) {
        let wy = min(hi.y, f32(y) + 1.) - max(lo.y, f32(y));
        for (var x = first.x; x < end.x; x++) {
            let wx = min(hi.x, f32(x) + 1.) - max(lo.x, f32(x));
            c += textureLoad(coarse, vec2(x, y) - u.coarse_rect.xy, 0) * wx * wy;
        }
    }
    return c / (w.x * w.y);
}

fn area(p: vec2<f32>, footprint: vec2<f32>) -> vec4<f32> {
    let w = max(footprint, vec2(1.));
    if all(w <= vec2(AVERAGED)) { return box_sample(p, w); }
    if u.coarse_block > 0. { return coarse_sample(p / u.coarse_block, w / u.coarse_block); }
    // Bound the cost of near-singular corner pins and extreme twist angles.
    let lo = p - 0.5 * w;
    if any(p + 0.5 * w <= vec2<f32>(u.src.xy)) || any(lo >= vec2<f32>(u.src.zw)) {
        return vec4(0.);
    }
    var c = vec4(0.);
    for (var y = 0; y < 4; y++) {
        for (var x = 0; x < 4; x++) {
            c += linear(lo + (vec2<f32>(f32(x), f32(y)) + 0.5) * w * 0.25, false);
        }
    }
    return c / 16.;
}

// AE's Bicubic (26.2.1, single pixels moved, turned and enlarged): -0.6.
fn cubic_weights(t: f32) -> vec4<f32> {
    let t2 = t * t;
    let t3 = t2 * t;
    return vec4(-0.6 * t + 1.2 * t2 - 0.6 * t3, 1. - 2.4 * t2 + 1.4 * t3, 0.6 * t + 1.8 * t2 - 1.4 * t3, -0.6 * t2 + 0.6 * t3);
}

fn cubic(p: vec2<f32>) -> vec4<f32> {
    let uv = p - 0.5;
    let i = vec2<i32>(floor(uv)) - 1;
    let x = cubic_weights(fract(uv.x));
    let y = cubic_weights(fract(uv.y));
    var c = vec4(0.);
    for (var j = 0; j < 4; j++) {
        for (var k = 0; k < 4; k++) {
            c += texel(i + vec2(k, j), false) * x[k] * y[j];
        }
    }
    return c;
}

fn rot(p: vec2<f32>, a: f32) -> vec2<f32> {
    let c = cos(a);
    let s = sin(a);
    return vec2(c * p.x - s * p.y, s * p.x + c * p.y);
}

fn center() -> vec2<f32> {
    return u.layer.xy + 0.5 * u.layer.zw;
}

// Value noise changes continuously between lattice points.
fn lattice(i: vec3<i32>) -> f32 {
    let k = vec3<u32>(i) * vec3(1597334677u, 3812015801u, 2798796415u);
    var n = k.x ^ k.y ^ k.z;
    n = (n ^ (n>>16u)) * 2246822519u;
    return f32(n ^ (n>>13u)) / 2147483648. - 1.;
}

fn noise_row(i: vec3<i32>, blend: f32) -> f32 {
    return mix(lattice(i), lattice(i + vec3(1, 0, 0)), blend);
}

fn noise(p: vec3<f32>, smoother: bool) -> f32 {
    let i = vec3<i32>(floor(p));
    let t = fract(p);
    let s = select(t * t * (3. - 2. * t), t * t * t * (t * (6. * t - 15.) + 10.), smoother);
    let z0 = mix(noise_row(i, s.x), noise_row(i + vec3(0, 1, 0), s.x), s.y);
    let z1 = mix(noise_row(i + vec3(0, 0, 1), s.x), noise_row(i + vec3(0, 1, 1), s.x), s.y);
    return mix(z0, z1, s.z);
}

// Turbulent Displace's noise (AE 26.2, measured on coordinate images): each
// lattice point runs through its own sequence of values at its own phase, so
// the field changes at a steady rate, decorrelating over about 112 degrees of
// Evolution (Cycle Evolution wraps the sequence).
fn evolving_point(i: vec2<i32>, z: f32) -> f32 {
    let t = z + 0.5 + 0.5 * lattice(vec3(i, -7919));
    let k = floor(t);
    let w = t - k;
    var a = i32(k);
    var b = a + 1;
    if val(8) > 0. {
        let period = max(2, i32(round(val(9) * 360. / 112.)));
        a = ((a % period) + period) % period;
        b = (a + 1) % period;
    }
    let seed = 13 * i32(val(10));
    let norm = inverseSqrt(w * w + (1. - w) * (1. - w));
    return mix(lattice(vec3(i, a + seed)), lattice(vec3(i, b + seed)), w) * norm;
}

fn evolving_noise(p: vec3<f32>, smoother: bool) -> f32 {
    let i = vec2<i32>(floor(p.xy));
    let t = fract(p.xy);
    let s = select(t * t * (3. - 2. * t), t * t * t * (t * (6. * t - 15.) + 10.), smoother);
    return mix(mix(evolving_point(i, p.z), evolving_point(i + vec2(1, 0), p.z), s.x),
               mix(evolving_point(i + vec2(0, 1), p.z), evolving_point(i + vec2(1, 1), p.z), s.x), s.y);
}

// The AE coordinate probes show that vertical displacement is constant down
// each column and horizontal displacement across each row. Bulge and Twist
// use the same scalar field, with their vectors a quarter-turn apart. Gains:
// AE's displacement sd per axis is 0.42 Amount at Size 100 (Bulge Smoother
// half that).
fn turbulence_field(p: vec3<f32>, mode: i32) -> vec2<f32> {
    let smoother = mode >= 5 && mode <= 7;
    let a = vec3(14.31, 5.19, 2.07);
    let b = vec3(3.79, 41.83, 7.17);
    if mode >= 9 {
        let h = evolving_noise(vec3(0., p.y, p.z) + b, false);
        let v = evolving_noise(vec3(p.x, 0., p.z) + a, false);
        return 1.09 * vec2(select(h, 0., mode == 9), select(v, 0., mode == 10));
    }
    if mode == 2 || mode == 3 || mode == 6 || mode == 7 {
        let step = vec2(0.35, 0.);
        let dx = evolving_noise(p + a + step.xyy, smoother) - evolving_noise(p + a - step.xyy, smoother);
        let dy = evolving_noise(p + a + step.yxy, smoother) - evolving_noise(p + a - step.yxy, smoother);
        return select(0.98, 0.38, smoother) * select(vec2(dx, dy), vec2(-dy, dx), mode == 3 || mode == 7);
    }
    return select(0.98, 0.9, smoother) * vec2(evolving_noise(p + a, smoother), evolving_noise(p + b, smoother));
}

fn turbulent(p: vec2<f32>) -> vec2<f32> {
    let mode = i32(val(1));
    let size = val(3) * u.scale;
    // AE: features about 1.9 Size across; the displacement scales with Size.
    var xy = (p - pt(4)) / (1.9 * size);
    var z = val(6) / 112.;
    if val(8) > 0. {
        z = fract(val(6) / (360. * val(9))) * f32(max(2, i32(round(val(9) * 360. / 112.))));
    }
    // Octaves add up (AE: sd 1.36, 1.51, 1.58 times one octave's at
    // Complexity 2, 3, 6): weights 1, 0.93, then 0.69 times the one before,
    // each 1.5 times finer (the field's correlation length shrinks only from
    // 112 to 86 px from Complexity 1 to 6).
    var d = vec2(0.);
    var amp = 1.;
    for (var i = 0; i < i32(ceil(val(5))); i++) {
        d += amp * min(1., val(5) - f32(i)) * turbulence_field(vec3(xy, z), mode);
        amp = select(amp * 0.69, 0.93, i == 0);
        xy = xy * 1.5 + 3.7;
        z = z * 1.5 + 0.9;
    }
    let pin = i32(val(12));
    let locked = pin >= 11;
    let edges = select(pin, pin - 8, locked);
    let span = min(vec2(size * 0.9), 0.5 * u.layer.zw);
    let lo = clamp((p - u.layer.xy) / span, vec2(0.), vec2(1.));
    let hi = clamp((u.layer.xy + u.layer.zw - p) / span, vec2(0.), vec2(1.));
    var weight = vec2(1.);
    if edges == 3 {
        weight = min(lo, hi);
    } else if edges == 4 {
        weight.y = min(lo.y, hi.y);
    } else if edges == 5 {
        weight.x = min(lo.x, hi.x);
    } else if edges == 6 {
        weight.x = lo.x;
    } else if edges == 7 {
        weight.x = hi.x;
    } else if edges == 8 {
        weight.y = lo.y;
    } else if edges == 9 {
        weight.y = hi.y;
    }
    weight = 0.5 - 0.5 * cos(weight * TAU * 0.5);
    if locked {
        weight = vec2(min(weight.x, weight.y));
    }
    return p + d * (val(2) * size * 0.01) * weight;
}

fn wave_noise(step: i32) -> f32 {
    let i = step & 255;
    return u.noise[i / 4][i % 4];
}

// `step`: where it is in the 2048 steps of a cycle AE 26 has.
fn waveform(step: i32, mode: i32) -> f32 {
    let t = f32(step & 2047) / 2048.;
    let tri = 4. * abs(t - 0.5) - 1.;
    let half_arc = 2. * fract(2. * t) - 1.;
    let circle = sqrt(max(0., 1. - half_arc * half_arc));
    if mode == 2 {
        return select(1., -1., t < 0.5);
    }
    if mode == 3 {
        return tri;
    }
    if mode == 4 {
        return 1. - 2. * t;
    }
    if mode == 5 {
        return select(circle, -circle, t < 0.5);
    }
    if mode == 6 {
        let arc = 2. * t - 1.;
        return 2. * sqrt(max(0., 1. - arc * arc)) - 1.;
    }
    if mode == 7 {
        return select(1. - circle, circle - 1., t < 0.5);
    }
    if mode == 8 {
        return wave_noise(step >> 3u);
    }
    if mode == 9 {
        // Between two of its numbers: a cubic through four.
        let i = step >> 3u;
        let x = f32(step & 7) / 8.;
        let a = wave_noise(i - 1);
        let b = wave_noise(i);
        let c = wave_noise(i + 1);
        let d = wave_noise(i + 2);
        return b + 0.5 * x * (c - a + x * (2. * a - 5. * b + 4. * c - d + x * (3. * (b - c) + d - a)));
    }
    return -sin(TAU * t);
}

// How much of the wave there is `at` a sample, of `size` of them.
fn wave_pinning(at: vec2<f32>, size: vec2<f32>) -> f32 {
    let lo = min(4. * at / size, vec2(1.));
    let hi = min(4. * (size - 1. - at) / size, vec2(1.));
    let center = 4. * (at - 0.5 * size) / size.x;
    switch i32(val(6)) {
        case 2: { return lo.x * lo.y * hi.x * hi.y; }
        case 3: { return min(dot(center, center), 1.); }
        case 5: { return lo.x; }
        case 6: { return lo.y; }
        case 7: { return hi.x; }
        case 8: { return hi.y; }
        case 10: { return lo.y * hi.y; }
        case 11: { return lo.x * hi.x; }
        default: { return 1.; }
    }
}

// Measured on the pin, taper and wave amplitude ramps.
fn bell_falloff(t: f32) -> f32 {
    return max(0., (exp(-2.3781 * t * t) - 0.09255) / 0.90745);
}

// Coordinate grids put the radius steps at 1/16 px. On Pythagorean
// diagonals, rounding the slope and its length separately matters.
fn radial_distance(delta: vec2<f32>) -> f32 {
    let axes = abs(delta);
    let major = max(axes.x, axes.y);
    if major == 0. { return 0.; }
    let slope = floor(256. * min(axes.x, axes.y) / major + 1e-5) / 256.;
    let length_factor = round(16384. * sqrt(1. + slope * slope)) / 16384.;
    return floor(16. * major * length_factor) / 16.;
}

// The comb's stripe width measures the square area sampler independently
// of the angular falloff measured by the coordinate ramps.
fn twirl_profile(t: f32) -> vec2<f32> {
    let d = t - 0.50088;
    return max(vec2(0.), (exp(-vec2(3.106 * t * t, 9.477 * d * d)) - 0.09255) / 0.90745);
}

fn spherize(p: vec2<f32>) -> vec2<f32> {
    let c = pt(2) + 0.5;
    let d = p - c;
    let r = length(d);
    let radius = val(1) * u.scale;
    if r >= radius || r == 0. {
        return p;
    }
    let t = r / radius;
    return c + d * t / sin(t * 0.25 * TAU);
}

fn ripple(p: vec2<f32>) -> vec2<f32> {
    let d = p - pt(2) - 0.5;
    let r = radial_distance(d);
    let radius = length(u.layer.zw) * val(1) * 0.01;
    if r == 0. || r >= radius { return p; }
    // The two neighbouring radii carry displacement in asymmetric mode
    // and displacement per unit radius in symmetric mode.
    let samples = floor(r) + vec2(0., 1.);
    let span = ceil(radius) + 2.;
    let envelope = vec2(bell_falloff(samples.x / span), bell_falloff(samples.y / span));
    let phase = 0.5 * samples / (val(5) * u.scale) - val(4) * u.time + val(7) / 360.;
    var wave = cos(TAU * phase);
    let symmetric = val(3) == 2.;
    if symmetric {
        wave /= max(samples, vec2(1.));
        if samples.x == 0. { wave.x = 0.; }
    }
    let amplitude = mix(envelope.x, envelope.y, fract(r)) * mix(wave.x, wave.y, fract(r));
    let height = 0.25 * val(6) * u.scale * amplitude;
    return p + select(vec2(1.), d, symmetric) * height;
}

fn polar(p: vec2<f32>) -> vec2<f32> {
    let xy = p - 0.5 - u.layer.xy;
    let d = xy - 0.5 * u.layer.zw;
    var s = vec2(0.);
    if val(2) == 1. {
        let a = select(atan2(d.x, d.y), 0., all(d == vec2(0.)));
        s = vec2((0.5 + a / TAU) * u.layer.z * 0.99664, length(d) * 2.);
    } else {
        let a = TAU * xy.x / u.layer.z;
        s = 0.5 * u.layer.zw - vec2(cos(a), sin(a)) * xy.y * 0.5 * length(u.layer.zw) / u.layer.w;
    }
    return mix(p, u.layer.xy + 0.5 + s, val(1));
}

// AE (26.2.1, pixel for pixel): every sample is moved by whole samples and
// takes the source pixel it comes to.
fn wave_color(p: vec2<f32>) -> vec4<f32> {
    let a = radians(val(4));
    let axis = vec2(cos(a), sin(a));
    let cardinal = round(axis);
    let across = select(axis, cardinal, abs(axis - cardinal) < vec2(1e-6));
    let count = f32(u.wave.w);
    let height = val(2) * u.scale * count * across;
    let first = vec2<i32>(floor(p - u.layer.xy)) * u.wave.w;
    var c = vec4(0.);
    for (var y = 0; y < u.wave.w; y++) {
        for (var x = 0; x < u.wave.w; x++) {
            let at = first + vec2(x, y);
            // From the sample's top right. The number wraps past 32768 steps,
            // and loses its fraction towards 0.
            let step = (u.wave.z + (at.x + 1) * u.wave.x + at.y * u.wave.y) / 65536;
            let wave = waveform(step, i32(val(1))) * wave_pinning(vec2<f32>(at), u.layer.zw * count);
            let to = vec2<f32>(vec2(x, y)) + 0.5 + floor(height * wave + 0.0001);
            c += texel(vec2<i32>(floor(p - 0.5 + to / count)), false);
        }
    }
    return c / (count * count);
}

fn projective(p: vec2<f32>, corner: bool) -> vec4<f32> {
    return projected(p, corner, u.inverse, vec4(val(8), val(3), val(4), val(11)));
}

fn projected(p: vec2<f32>, corner: bool, inverse: mat3x3<f32>, look: vec4<f32>) -> vec4<f32> {
    let bias = select(0., 0.5, corner);
    let v = inverse * vec3(p - bias, 1.);
    if abs(v.z) < 1e-8 {
        return vec4(0.);
    }
    var q = v.xy / v.z + bias;
    var dx = (inverse[0].xy - inverse[0].z * v.xy / v.z) / v.z;
    var dy = (inverse[1].xy - inverse[1].z * v.xy / v.z) / v.z;
    if corner && val(0) != 0. {
        let r = pin_remap(v.xy / v.z);
        q = r.xy + bias;
        dx *= r.zw;
        dy *= r.zw;
        return pinned(r.xy, dx, dy);
    }
    let footprint = abs(dx) + abs(dy);
    if !corner {
        let opacity = look.x * 0.01;
        // Pure rotations and skews preserve AE's sampling. Below 100 % it
        // averages, Bicubic or not.
        if min(abs(look.y), select(abs(look.z), abs(look.y), look.w > 0.)) < 100. {
            let width = vec2(length(vec2(dx.x, dy.x)), length(vec2(dx.y, dy.y)));
            return area(q, 0.992 * width) * opacity;
        }
        if val(12) == 2. {
            return cubic(q) * opacity;
        }
        return linear(q, false) * opacity;
    }
    return area(q, footprint);
}

// What a pixel can hold: Bicubic goes past it on both sides of an edge.
fn within_range(c: vec4<f32>) -> vec4<f32> {
    let alpha = saturate(c.a);
    if u.store == 1u { return vec4(c.rgb * select(1., alpha / c.a, c.a > 1.), alpha); }
    return vec4(clamp(c.rgb, vec3(0.), vec3(alpha)), alpha);
}

// Motion blur: the mean of the shutter samples, premultiplied.
fn transform_color(p: vec2<f32>) -> vec4<f32> {
    if u.blur_count == 0u {
        return projective(p, false);
    }
    var c = vec4(0.);
    for (var i = 0u; i < u.blur_count; i++) {
        c += within_range(projected(p, false, u.blur[i].inverse, u.blur[i].look));
    }
    return c / f32(u.blur_count);
}

// CC Power Pin (AE 26.2.1): the mean of an area of the picture as wide and as high
// as the longer of a pixel's two steps, fading out over a pixel and a half of the
// screen outside each of the picture's edges. `s`: a pixel index.
fn pinned(s: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>) -> vec4<f32> {
    let step = max(vec2(length(vec2(dx.x, dy.x)), length(vec2(dx.y, dy.y))), vec2(1e-6));
    let outside = max(u.layer.xy - s, s - u.layer.xy - u.layer.zw) / step;
    let seen = saturate(1. - outside / 1.5);
    if seen.x * seen.y <= 0. { return vec4(0.); }
    return area(s + 0.5, max(abs(dx), abs(dy))) * seen.x * seen.y;
}

// CC Power Pin, pixel indices (centres on integers): `s` from the perspective
// map in the unit square's terms e (0 to 1 between the picture's corners),
// remapped per axis by e -> e / (k - (k - 1) e). Returns the remapped point and
// the remap's slope.
fn pin_remap(s: vec2<f32>) -> vec4<f32> {
    let k = u.params[6].yz;
    let e = (s - u.layer.xy) / u.layer.zw;
    let d = k - (k - 1.) * e;
    return vec4(u.layer.xy + u.layer.zw * e / d, k / (d * d));
}

fn corner_color(p: vec2<f32>) -> vec4<f32> {
    if val(0) != 0. && val(7) != 0. {
        // Unstretch: (1 - t) x bilinear + t x perspective of the layer's
        // point, both between the picture's corners.
        let t = clamp(val(6), 0., 1.);
        let a = pt(2);
        let dx = pt(3) - a;
        let dy = pt(4) - a;
        let twist = pt(5) - pt(3) - pt(4) + a;
        var s: array<vec2<f32>, 3>;
        for (var i = 0; i < 3; i++) {
            let o = p - 0.5 + vec2(f32(i == 1), f32(i == 2));
            let q = (o - u.layer.xy) / u.layer.zw;
            let v = u.inverse * vec3(o, 1.);
            s[i] = mix(a + dx*q.x + dy*q.y + twist*q.x*q.y, v.xy / v.z, t);
        }
        return pinned(s[0], s[1] - s[0], s[2] - s[0]);
    }
    return projective(p, true);
}

fn twirl_color(p: vec2<f32>) -> vec4<f32> {
    let c = pt(3) + 0.5;
    let d = p - c;
    let r = radial_distance(d);
    let radius = length(u.layer.zw) * val(2) * 0.01;
    if r >= radius || val(1) == 0. { return linear(p, false); }
    let lo = floor(2. * r) * 0.5;
    let span = ceil(radius);
    let profile = mix(twirl_profile(lo / span), twirl_profile((lo + 0.5) / span), r - lo);
    let angle = radians(val(1));
    return area(c + rot(d, -angle * profile.x), vec2(1. + abs(angle) * profile.y));
}

fn optics_color(p: vec2<f32>) -> vec4<f32> {
    let size = u.layer.zw;
    let d = p - pt(4);
    let r = length(d);
    let a = radians(val(1)) * 0.5;
    if a < 0.00001 || r == 0. {
        return linear(p, false);
    }
    var span = size.x * 0.5;
    if val(3) == 2. {
        span = size.y * 0.5;
    } else if val(3) == 3. {
        span = length(size) * 0.5;
    }
    let k = tan(a) / span;
    let rr = r * k;
    let reverse = val(2) > 0.;
    var zoom2 = 1.;
    if val(5) > 0. {
        let corner = length(0.5 * size) * k;
        let edge_scale = inverseSqrt(1. + corner * corner);
        let optimal = 2. / (1. + edge_scale);
        zoom2 = select(optimal * optimal, edge_scale * edge_scale, reverse);
    }
    let denom = zoom2 + select(-rr * rr, rr * rr, reverse);
    if denom <= 0. {
        return vec4(0.);
    }
    let magnification = inverseSqrt(denom);
    let q = pt(4) + d * magnification;
    if reverse { return linear(q, false); }
    // Measured stripe coverage grows with the change in radial magnification
    // from the centre. Project this width onto the two source axes.
    let width = 2. * TAU * (magnification - inverseSqrt(zoom2)) * abs(d) / r;
    return box_sample(q, width);
}

fn polar_color(p: vec2<f32>) -> vec4<f32> {
    let q = polar(p);
    if val(2) == 1. && q.x >= f32(u.src.z) - 0.5 && q.y >= f32(u.src.y) + 0.5 && q.y <= f32(u.src.w) - 0.5 {
        return linear(q, true);
    }
    return linear(q, false);
}

fn offset_color(p: vec2<f32>) -> vec4<f32> {
    return mix(linear(p + center() - pt(1), true), linear(p, false), val(2));
}

fn mirror_color(p: vec2<f32>) -> vec4<f32> {
    let n = rot(vec2(1., 0.), radians(val(2)));
    let q = p - 2. * max(0., dot(p - pt(1) - 0.5, n)) * n;
    return linear(q, false);
}

fn spherize_color(p: vec2<f32>) -> vec4<f32> {
    return linear(spherize(p), false);
}

fn ripple_color(p: vec2<f32>) -> vec4<f32> {
    return linear(ripple(p), false);
}

fn bulge_color(p: vec2<f32>) -> vec4<f32> {
    let radii = vec2(val(1), val(2)) * u.scale;
    let d = p - (pt(3) + 0.5);
    if min(radii.x, radii.y) == 0. || val(4) == 0. { return linear(p, false); }
    let r = length(d / radii);
    var inside = r < 1.;
    if abs(r - 1.) < 2e-7 {
        // High AA has a hard cutoff. At an exact lattice tie all coordinates
        // below are representable, so the scaled aspect error preserves the
        // last-bit decision of the original ellipse without GPU doubles.
        let square = max(0., radii.x * radii.x - d.x * d.x);
        let estimate = sqrt(square);
        let vertical = estimate + fma(-estimate, estimate, square) / max(2. * estimate, 1e-20);
        let y = abs(d.y);
        if y > 0. && y * radii.x == vertical * radii.y {
            let step = vertical - bitcast<f32>(bitcast<u32>(vertical) - 1u);
            let ulps = round(-y * u.bulge_aspect_error / step);
            let scaled_y = bitcast<f32>(bitcast<u32>(vertical) - u32(max(0., ulps)));
            let radius2 = radii.x * radii.x;
            let prev_x = bitcast<f32>(bitcast<u32>(radii.x) - 1u);
            let prev_r2 = bitcast<f32>(bitcast<u32>(radius2) - 1u);
            let cutoff = select(radius2, prev_r2, radius2 - prev_r2 < radii.x * (radii.x - prev_x));
            inside = fma(d.x, d.x, scaled_y * scaled_y) < cutoff;
        } else {
            inside = y * radii.x < vertical * radii.y;
        }
    }
    // The angular lookup advances in steps of 1/400 radian.
    let angle = floor(r * (100. * TAU)) / 400.;
    if !inside || angle == 0. { return linear(p, false); }
    let ratio = r / sin(angle);
    var delta = val(4) * (ratio - 1.);
    if val(5) > 0. {
        let distance = (1. - r) * max(radii.x, radii.y);
        delta *= 1. - bell_falloff(distance / (val(5) * u.scale));
    }
    if val(7) > 0. {
        let uv = (p - 0.5 - u.layer.xy) / u.layer.zw;
        let edge = 4. * min(uv, 1. - uv);
        delta *= bell_falloff(1. - clamp(min(edge.x, edge.y), 0., 1.));
    }
    let q = p + delta * d;
    let width = select(1., 2. * val(4) * r * r * ratio, val(6) == 2.);
    return area(q, vec2(width));
}

fn turbulent_color(p: vec2<f32>) -> vec4<f32> {
    let high = val(14) == 2. && val(2) != 0.;
    if !high {
        return linear(turbulent(p), false);
    }
    var c = vec4(0.);
    for (var j = 0u; j < 4u; j++) {
        let offset = vec2<f32>(f32(j % 2u), f32(j / 2u)) * 0.5 - 0.25;
        c += linear(turbulent(p + offset), false);
    }
    return c * 0.25;
}

@compute @workgroup_size(8, 8, 1)
fn warp(@builtin(global_invocation_id) id: vec3<u32>) {
    let t = vec2<i32>(id.xy);
    if any(t >= u.dst.zw - u.dst.xy) {
        return;
    }
    let p = vec2<f32>(t + u.dst.xy) + 0.5;
    textureStore(dst, t, fx_stored(SAMPLE_COLOR(p), u.store));
}
