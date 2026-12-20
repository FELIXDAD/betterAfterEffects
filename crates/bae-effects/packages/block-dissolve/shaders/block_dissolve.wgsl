// Block Dissolve, matched to AE 26.2 renders (crates/bae-effects/tests/ae/categories/transition.md):
//
// - Grid: the block of render pixel x is (x * round(65536 / size)) >> 16, a
//   16.16 fixed-point reciprocal. Where 65536 / size rounds down (3, 5, 7, 12,
//   13, 15, 100 px …) every block starts a pixel after size * k.
// - Without Soft Edges and Feather a pixel is all its block's: 0 or 1.
// - Soft Edges interpolate between block centres, a box of one block over
//   the blocks. Feather is a tent of half-width about Feather px (fitted).
// - Which block goes first is BAE's own hash: AE's order is not reproduced.

fn block_visible(cell: vec2<i32>) -> f32 {
    return select(0.0, 1.0, bae_hash(0u, cell) >= params.transition_completion * 0.01);
}

// 16.16 reciprocal of a block size (render pixels) as AE rounds it.
fn fixed_inverse(size: f32) -> u32 {
    return u32(clamp(round(65536.0 / max(size, 1.0)), 1.0, 65536.0));
}

// Half-width of the Feather tent (full-resolution px), from AE renders of
// Feather 1–40 (mean error about 1/255 each).
fn feather_width(f: f32) -> f32 {
    if f <= 0.0 { return 0.0; }
    var tab = array<vec2<f32>, 12>(
        vec2<f32>(1.0, 2.0), vec2<f32>(2.0, 2.7), vec2<f32>(3.0, 4.0), vec2<f32>(4.0, 5.1),
        vec2<f32>(6.0, 6.7), vec2<f32>(8.0, 8.3), vec2<f32>(10.0, 10.2), vec2<f32>(12.0, 12.0),
        vec2<f32>(16.0, 15.4), vec2<f32>(20.0, 19.0), vec2<f32>(30.0, 27.8), vec2<f32>(40.0, 36.5));
    if f < 1.0 { return 2.0 * f; }
    for (var i = 0; i < 11; i++) {
        let a = tab[i];
        let b = tab[i + 1];
        if f <= b.x { return mix(a.y, b.y, (f - a.x) / (b.x - a.x)); }
    }
    return 36.5 + 0.87 * (f - 40.0);
}

// Antiderivative of the CDF of a tent of half-width h (area 1).
fn tent_cdf_integral(t: f32, h: f32) -> f32 {
    if t <= -h { return 0.0; }
    if t <= 0.0 { let u = t + h; return u * u * u / (6.0 * h * h); }
    if t <= h { let u = h - t; return h / 6.0 + t + (u * u * u - h * h * h) / (6.0 * h * h); }
    return t;
}

fn tent_cdf(t: f32, h: f32) -> f32 {
    if t <= -h { return 0.0; }
    if t <= 0.0 { let u = t + h; return u * u / (2.0 * h * h); }
    if t <= h { let u = h - t; return 1.0 - u * u / (2.0 * h * h); }
    return 1.0;
}

// CDF of a box of width w convolved with a tent of half-width h.
fn kernel_cdf(t: f32, w: f32, h: f32) -> f32 {
    if h < 1e-3 { return clamp(t / max(w, 1e-6) + 0.5, 0.0, 1.0); }
    if w < 1e-3 { return tent_cdf(t, h); }
    return (tent_cdf_integral(t + 0.5 * w, h) - tent_cdf_integral(t - 0.5 * w, h)) / w;
}

// Cells summed per axis. Tiny blocks under a wide Feather (1 px blocks,
// Feather above about 7) take every k-th cell instead, on a lattice fixed
// across pixels: the same mean and smoothness, not the same noise as
// summing them all, at a bounded cost.
const MAX_CELLS: i32 = 16;

// The first pixel of cell k on an axis (AE's fixed point: (x * inv) >> 16).
fn cell_start(k: i32, inv: i32) -> i32 {
    let num = k * 65536;
    return select(num / inv, (num + inv - 1) / inv, num >= 0);
}

fn cell_of(x: i32, inv: i32) -> i32 {
    return (x * inv) >> 16u;
}

// Feather on the pixels of the hard mask: a discrete tent t -> max(0, 1 - |t| / h)
// (AE's Feather 1 is exactly 1 2 1). The sum of its taps at t <= T, unnormalised.
fn tent_taps_rising(t: i32, n: i32, h: f32) -> f32 {
    if t < -n { return 0.0; }
    let m = f32(t + n + 1);
    return m + m * f32(t - n) / (2.0 * h);
}

fn tent_taps_below(t: i32, n: i32, h: f32, total: f32) -> f32 {
    if t >= n { return total; }
    if t < 0 { return tent_taps_rising(t, n, h); }
    return total - tent_taps_rising(-t - 1, n, h);
}

fn block_dissolve(c: vec4<f32>, px: BaePixel) -> vec4<f32> {
    if params.transition_completion >= 100.0 { return vec4<f32>(0.0); }
    let size = max(vec2<f32>(params.block_width, params.block_height) * frame.downsample, vec2<f32>(1.0));
    let inv = vec2<u32>(fixed_inverse(size.x), fixed_inverse(size.y));
    let p = vec2<i32>(floor(px.layer_pos * frame.downsample));
    let soft = params.soft_edges_best_quality != 0u;
    let h = feather_width(params.feather) * frame.downsample.x;
    let n = i32(ceil(h)) - 1;
    if !soft && n <= 0 {
        // Exact integer cell, as AE's fixed point.
        let q = vec2<u32>(max(p, vec2<i32>(0)));
        return c * block_visible(vec2<i32>((q * inv) >> vec2<u32>(16u)));
    }
    // Weight of each cell along x (computed once), then along y per row.
    var wxs: array<f32, MAX_CELLS>;
    var lo: vec2<i32>;
    var hi: vec2<i32>;
    let iv = vec2<i32>(inv);
    let taps = 1.0 + 2.0 * f32(n) - f32(n * (n + 1)) / h;
    let step = 65536.0 / vec2<f32>(inv);
    let x = vec2<f32>(p);
    if soft {
        // Soft Edges: a box of one cell (interpolation between cell centres
        // at whole pixel positions), with Feather as a tent over it.
        let reach = 0.5 * step + vec2<f32>(h);
        lo = vec2<i32>(floor((x - reach) / step));
        hi = vec2<i32>(floor((x + reach) / step));
    } else {
        // The hard mask's pixels under a discrete tent, cell by cell.
        lo = vec2<i32>(cell_of(p.x - n, iv.x), cell_of(p.y - n, iv.y));
        hi = vec2<i32>(cell_of(p.x + n, iv.x), cell_of(p.y + n, iv.y));
    }
    let stride = max((hi - lo) / vec2<i32>(MAX_CELLS - 1) + vec2<i32>(1), vec2<i32>(1));
    lo = vec2<i32>(floor(vec2<f32>(lo) / vec2<f32>(stride))) * stride;
    let last = min(hi, lo + stride * vec2<i32>(MAX_CELLS - 1));
    for (var kx = lo.x; kx <= last.x; kx += stride.x) {
        var wx: f32;
        if soft {
            let b = f32(kx) * step.x;
            wx = kernel_cdf(x.x - b, step.x, h) - kernel_cdf(x.x - b - step.x, step.x, h);
        } else {
            wx = tent_taps_below(p.x - cell_start(kx, iv.x), n, h, taps)
                - tent_taps_below(p.x - cell_start(kx + 1, iv.x), n, h, taps);
        }
        wxs[(kx - lo.x) / stride.x] = wx;
    }
    var total = 0.0;
    var covered = 0.0;
    for (var ky = lo.y; ky <= last.y; ky += stride.y) {
        var wy: f32;
        if soft {
            let a = f32(ky) * step.y;
            wy = kernel_cdf(x.y - a, step.y, h) - kernel_cdf(x.y - a - step.y, step.y, h);
        } else {
            wy = tent_taps_below(p.y - cell_start(ky, iv.y), n, h, taps)
                - tent_taps_below(p.y - cell_start(ky + 1, iv.y), n, h, taps);
        }
        if wy <= 0.0 { continue; }
        var row = 0.0;
        var row_weight = 0.0;
        for (var kx = lo.x; kx <= last.x; kx += stride.x) {
            let wx = wxs[(kx - lo.x) / stride.x];
            row += wx * block_visible(vec2<i32>(kx, ky));
            row_weight += wx;
        }
        total += wy * row;
        covered += wy * row_weight;
    }
    return c * select(0.0, total / covered, covered > 0.0);
}
