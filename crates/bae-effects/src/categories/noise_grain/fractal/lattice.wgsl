// The noise's lattice: what both passes know of it.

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
    unused: u32,
}

// AE's contrast about 0.5 for each axis it runs a B-spline along: evolution
// here, x and y of the Spline noise (1.3 for the two together).
const SPLINE_CONTRAST: f32 = 1.14;

// Uniform cubic B-spline weights at t.
fn bspline(t: f32) -> vec4<f32> {
    let t2 = t * t;
    let t3 = t2 * t;
    return vec4<f32>(1.0 - 3.0 * t + 3.0 * t2 - t3, 4.0 - 6.0 * t2 + 3.0 * t3, 1.0 + 3.0 * t + 3.0 * t2 - 3.0 * t3, t3) / 6.0;
}

// Deterministic 0..1 noise (PCG) for four seeds, each mixed with the cell.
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
    let mixed = (bitcast<u32>(cell.x) * 747796405u) ^ (bitcast<u32>(cell.y) * 2891336453u);
    let z = e.phase + hash_values(vec4<u32>(e.seed ^ 0x68e31da4u ^ mixed)).x;
    let k = floor(z);
    // Four successive planes. In a cycle k is 0 .. period, so two subtractions
    // wrap them (period >= 2).
    var planes = vec4<i32>(i32(k)) + vec4<i32>(0, 1, 2, 3);
    if e.period > 0 {
        planes -= select(vec4<i32>(0), vec4<i32>(e.period), planes >= vec4<i32>(e.period));
        planes -= select(vec4<i32>(0), vec4<i32>(e.period), planes >= vec4<i32>(e.period));
    }
    let seeds = bitcast<vec4<u32>>(planes) * 0x9e3779b9u + e.seed;
    let values = hash_values(seeds ^ vec4<u32>(mixed));
    return 0.5 + SPLINE_CONTRAST * (dot(bspline(z - k), values) - 0.5);
}
