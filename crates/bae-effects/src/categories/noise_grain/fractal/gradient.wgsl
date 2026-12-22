// Turbulent Noise's noise, from the lattice of knots.wgsl.
@group(0) @binding(2) var<storage, read> values: array<vec2<u32>>;

// What a knot adds at a distance d from it.
fn from_knot(packed: vec2<u32>, d: vec2<f32>) -> f32 {
    return bitcast<f32>(packed.x) + dot(unpack2x16snorm(packed.y), d);
}

fn noise_at(q: vec2<f32>, footprint: vec2<f32>, grid: vec2<i32>, i: u32) -> f32 {
    let base = floor(q);
    let cell = vec2<i32>(base);
    let d = q - base;
    var knots: array<vec2<u32>, 4>;
    if STORED {
        let at = grid.x + cell.y * grid.y + cell.x;
        knots = array<vec2<u32>, 4>(values[at], values[at + 1], values[at + grid.y], values[at + grid.y + 1]);
    } else {
        let o = u.octave[i];
        let seed = u.evolution.seed;
        knots = array<vec2<u32>, 4>(knot(cell, o.plane, o.depth, seed),
            knot(cell + vec2<i32>(1, 0), o.plane, o.depth, seed),
            knot(cell + vec2<i32>(0, 1), o.plane, o.depth, seed),
            knot(cell + 1, o.plane, o.depth, seed));
    }
    let below = from_knot(knots[2], d - vec2<f32>(0.0, 1.0));
    if u.noise_type == 1u { return 0.5 + below; }
    let w = ease(d);
    let top = mix(from_knot(knots[0], d), from_knot(knots[1], d - vec2<f32>(1.0, 0.0)), w.x);
    return 0.5 + mix(top, mix(below, from_knot(knots[3], d - 1.0), w.x), w.y);
}
