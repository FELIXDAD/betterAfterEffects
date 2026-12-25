// Subscale: the noise finer by a power of two that rises with f's distance from
// the middle, the same in every octave.
fn subscale(pixel: vec2<f32>, f: f32) -> f32 {
    let far = 2.0 * f - 1.0;
    let level = min(4.0 * far * far, 4.0);
    let k = u32(level);
    var v = 0.0;
    for (var i = 0u; i < u.octaves; i++) {
        let m = u.octave[i].matrix;
        let q = m.xy * pixel.x + m.zw * pixel.y + u.octave[i].origin;
        let footprint = u.octave[i].footprint;
        var here: f32;
        var next: f32;
        // Nine pixels of ten are in the first step.
        if k == 0u {
            here = noise_at(q, footprint, u.octave[i].grids.xy, i);
            next = noise_at(finer(q, 1u), 2.0 * footprint, u.octave[i].grids.zw, i);
        } else {
            let stored = u.octave[i].finest.y != 0;
            let by = f32(1u << k) * footprint;
            if k == 1u { here = noise_at(finer(q, 1u), by, u.octave[i].grids.zw, i); }
            else if k == 2u && stored { here = noise_at(finer(q, 2u), by, u.octave[i].finest, i); }
            else { here = unstored(finer(q, k), by, i); }
            if k == 1u && stored { next = noise_at(finer(q, 2u), 2.0 * by, u.octave[i].finest, i); }
            else { next = unstored(finer(q, k + 1u), 2.0 * by, i); }
        }
        v += u.octave[i].weight * mix(here, next, level - f32(k));
    }
    return v;
}

// 2^k times as fine about a lattice point (`second` in mod.rs), each in its own part
// of the lattice.
fn finer(q: vec2<f32>, k: u32) -> vec2<f32> {
    return (q - 0.5) * f32(1u << k) + 0.5 + 131.0 * f32(k);
}

// The noise where the first pass has no values. Cells no larger than a pixel: each
// pixel one value, with the spread of the interpolated ones.
fn unstored(q: vec2<f32>, footprint: vec2<f32>, i: u32) -> f32 {
    if min(footprint.x, footprint.y) > 0.8 {
        let spread = array<f32, 4>(1.0, 0.70, 0.74, 0.63);
        return 0.5 + spread[(u.noise_type - 1u) & 3u] * (lattice(vec2<i32>(floor(q)), u.evolution) - 0.5);
    }
    return own_noise_at(q, footprint, vec2<i32>(0), i);
}
