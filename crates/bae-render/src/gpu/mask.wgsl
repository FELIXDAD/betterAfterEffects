// Layer masks (src/mask.rs, AE-CMP-038..045).
//
// vs_edge/fs_edge: exact-area coverage accumulation. Each instance is one path
// edge; its quad spans the edge's rows from the edge to the texel containing the
// right bound of the path (right of it all windings cancel). A texel receives the signed area of the texel that lies to the right of
// the edge (within the edge's rows), so after additive blending every texel holds
// its winding number, fractional along edges (anti-aliasing). R: path.
// G: the expansion outline's coverage, drawn by tile instances (chan 2) that
// do not overlap: 1 for a tile wholly within the distance, else per texel from
// the distance to the tile's path segments (src/mask.rs, Outline).
//
// vs_full/fs_pass: resolve (fill rule, expansion), separable
// feather, and the combine pass (bilinear upsample, inversion and
// opacity, mode via fixed-function blending; a difference reads what it is
// from).
//
// Every mask of a frame shares atlas pages: each raster is a region with a zero
// gutter, draws are scissored to it, and reads stay inside it (src_rect).
// Everything is computed in region-local texels (and bilinear reads are done
// here from them, not by the sampler from page uv), so a region's texels do
// not depend on where the atlas put it: a raster kept from the frame before
// can be copied to its next place unchanged.

// chan 0: a path edge. chan 2: an outline tile, p0..p1 its texels, xmax the
// distance (layer px), weight the index of its first segment, pad how many
// (0: wholly within the distance). chan 3: a segment (never drawn), p0 and p1
// in layer px from the raster's origin, origin the layer px per texel.
struct Edge {
    // Ends in region texels.
    p0: vec2<f32>,
    p1: vec2<f32>,
    // The region's origin in its page, and the page (target) size.
    origin: vec2<f32>,
    size: vec2<f32>,
    // Right end of the quad (region texels), channel.
    xmax: f32,
    chan: u32,
    // Winding contribution: 1, or 1/N for variable-width feather contours.
    weight: f32,
    pad: f32,
}

struct Pass {
    // Target texel (in its region) -> source texel (in its region):
    // s = t * map.xy + map.zw.
    map: vec4<f32>,
    // The target region's origin in its page (x, y).
    origin: vec4<f32>,
    // First texel of the target's window (x, y) and of the source's (z, w):
    // regions hold windows of whole rasters, and texels are computed in the
    // whole raster's coordinates (the same as for a layer shown whole).
    window: vec4<f32>,
    // Blur direction (x, y), sigma (source texels), radius (taps each side).
    blur: vec4<f32>,
    // Output = a + b * coverage (x, y); kernel normalisation (z).
    value: vec4<f32>,
    // Source kind (0 winding, 1 coverage texels, 2 coverage bilinear, 3 the
    // same, its difference from t_under), fill rule (0 nonzero, 1 even-odd),
    // expansion (0 none, 1 grow, 2 shrink).
    mode: vec4<u32>,
    // The source region in its atlas page: origin (x, y), size (w, h) in texels.
    src_rect: vec4<f32>,
}

@group(0) @binding(0) var<storage, read> edges: array<Edge>;
@group(0) @binding(1) var<storage, read> passes: array<Pass>;
@group(0) @binding(2) var t_in: texture_2d<f32>;
@group(0) @binding(3) var s_linear: sampler;
// The masks merged before a difference: a copy, in the target's texels.
@group(0) @binding(4) var t_under: texture_2d<f32>;

struct EdgeOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) edge: u32,
}

@vertex
fn vs_edge(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> EdgeOut {
    let e = edges[ii];
    var x0 = floor(min(e.p0.x, e.p1.x));
    var x1 = max(floor(e.xmax) + 1.0, x0 + 1.0);
    var y0 = floor(min(e.p0.y, e.p1.y));
    var y1 = max(ceil(max(e.p0.y, e.p1.y)), y0 + 1.0);
    if e.chan == 2u {
        x0 = e.p0.x;
        y0 = e.p0.y;
        x1 = e.p1.x;
        y1 = e.p1.y;
    }
    let cx = vi == 1u || vi == 4u || vi == 5u;
    let cy = vi == 2u || vi == 3u || vi == 5u;
    let p = vec2<f32>(select(x0, x1, cx), select(y0, y1, cy)) + e.origin;
    var out: EdgeOut;
    out.pos = vec4<f32>(p.x / e.size.x * 2.0 - 1.0, 1.0 - p.y / e.size.y * 2.0, 0.0, 1.0);
    out.edge = ii;
    return out;
}

// Antiderivative of g(t) = clamp(1 - t, 0, 1): the covered fraction of a texel
// row [0, 1] to the right of x = t.
fn area_g(t: f32) -> f32 {
    if t <= 0.0 {
        return t;
    }
    if t >= 1.0 {
        return 0.5;
    }
    return t - 0.5 * t * t;
}

// Coverage of texel `cell` by the outline tile `e`: the texels within the
// distance of the path, ramping over one texel across it, counted in the 16 x
// 16 cells of it the mask touches (src/mask.rs, `touched`): the grown mask's
// (a positive distance), or what is left of a shrunk one's.
fn outline_cov(e: Edge, cell: vec2<f32>) -> f32 {
    let count = u32(e.pad);
    if count == 0u {
        return 1.0;
    }
    let first = u32(e.weight);
    let ps = edges[first].origin;
    let q = (cell + 0.5) * ps;
    var best = 3.0e38;
    var dir = vec2<f32>(0.0);
    for (var i = 0u; i < count; i++) {
        let s = edges[first + i];
        let ab = s.p1 - s.p0;
        let t = clamp(dot(q - s.p0, ab) / max(dot(ab, ab), 1e-20), 0.0, 1.0);
        let v = q - (s.p0 + ab * t);
        let d2 = dot(v, v);
        if d2 < best {
            best = d2;
            dir = v;
        }
    }
    let d = sqrt(best);
    // Layer px per texel across the boundary.
    var step = max(ps.x, ps.y);
    var n = vec2<f32>(0.0);
    if d > 1e-6 {
        step = length(ps * dir) / d;
        n = abs(dir) / d;
    }
    let grown = e.xmax > 0.0;
    var c = clamp((abs(e.xmax) - d) / step + 0.5, 0.0, 1.0);
    if min(n.x, n.y) < 1e-4 {
        // Along the texels: on a line between cells.
        return select(floor(c * 16.0 + 1e-3), ceil(c * 16.0 - 1e-3), grown) / 16.0;
    }
    if c > 0.0 && c < 1.0 {
        c += select(-1.0, 1.0, grown) * (n.x + n.y) / 32.0;
    }
    return clamp(c, 0.0, 1.0);
}

@fragment
fn fs_edge(in: EdgeOut) -> @location(0) vec4<f32> {
    let e = edges[in.edge];
    let cell = floor(in.pos.xy) - e.origin;
    if e.chan == 2u {
        return vec4<f32>(0.0, outline_cov(e, cell), 0.0, 0.0);
    }
    let ya = max(min(e.p0.y, e.p1.y), cell.y);
    let yb = min(max(e.p0.y, e.p1.y), cell.y + 1.0);
    if yb <= ya {
        discard;
    }
    let dy = e.p1.y - e.p0.y;
    let slope = (e.p1.x - e.p0.x) / dy;
    let ta = e.p0.x + (ya - e.p0.y) * slope - cell.x;
    let tb = e.p0.x + (yb - e.p0.y) * slope - cell.x;
    var avg: f32;
    if max(ta, tb) <= 0.0 {
        avg = 1.0;
    } else if min(ta, tb) >= 1.0 {
        discard;
    } else if abs(tb - ta) < 1e-4 {
        avg = clamp(1.0 - 0.5 * (ta + tb), 0.0, 1.0);
    } else {
        avg = (area_g(tb) - area_g(ta)) / (tb - ta);
    }
    return vec4<f32>(sign(dy) * (yb - ya) * avg * e.weight, 0.0, 0.0, 0.0);
}

struct FullOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) pass_index: u32,
}

@vertex
fn vs_full(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> FullOut {
    let uv = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    var out: FullOut;
    out.pos = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    out.pass_index = ii;
    return out;
}

// Windings are added up in half floats: where they cancel, or make 1, it can be
// a few 1/2048 off, all along a row. (The least a mask covers of a texel is one
// of its 256 cells.)
const LEAST: f32 = 1.0 / 512.0;

fn fill(w: f32, even_odd: bool) -> f32 {
    var c = min(abs(w), 1.0);
    if even_odd {
        c = abs(w - 2.0 * round(0.5 * w));
    }
    return select(select(c, 0.0, c < LEAST), 1.0, c > 1.0 - LEAST);
}

// Coverage of texel `cell` of the whole source raster (0 outside its window).
fn load_cov(pd: Pass, cell: vec2<i32>) -> f32 {
    let local = cell - vec2<i32>(pd.window.zw);
    if any(local < vec2<i32>(0)) || any(local >= vec2<i32>(pd.src_rect.zw)) {
        return 0.0;
    }
    let t = textureLoad(t_in, local + vec2<i32>(pd.src_rect.xy), 0);
    if pd.mode.x != 0u {
        return t.x;
    }
    var c = fill(t.x, pd.mode.y == 1u);
    if pd.mode.z == 1u {
        c = max(c, min(abs(t.y), 1.0));
    } else if pd.mode.z == 2u {
        c = c * (1.0 - min(abs(t.y), 1.0));
    }
    return c;
}

// Texel `cell` of the source region (0 in the gutter around it).
fn load_region(pd: Pass, cell: vec2<i32>) -> f32 {
    if any(cell < vec2<i32>(0)) || any(cell >= vec2<i32>(pd.src_rect.zw)) {
        return 0.0;
    }
    return textureLoad(t_in, cell + vec2<i32>(pd.src_rect.xy), 0).x;
}

// Three boxes in a row (src/mask.rs, `bell`).
fn bell(x: f32) -> f32 {
    let t = abs(x);
    let s = max(1.5 - t, 0.0);
    return select(0.5 * s * s, 0.75 - t * t, t < 0.5);
}

@fragment
fn fs_pass(in: FullOut) -> @location(0) vec4<f32> {
    let pd = passes[in.pass_index];
    // Target and source texels in their whole rasters' coordinates.
    let t = (in.pos.xy - pd.origin.xy) + pd.window.xy;
    let s = t * pd.map.xy + pd.map.zw;
    var c: f32;
    if pd.mode.x >= 2u {
        // Bilinear, half a texel into the region's zero gutter, no further.
        let p = clamp(s - pd.window.zw, vec2<f32>(-0.5), pd.src_rect.zw + 0.5) - 0.5;
        let i = floor(p);
        let f = p - i;
        let a = vec2<i32>(i);
        let top = mix(load_region(pd, a), load_region(pd, a + vec2<i32>(1, 0)), f.x);
        let bottom = mix(
            load_region(pd, a + vec2<i32>(0, 1)),
            load_region(pd, a + vec2<i32>(1, 1)),
            f.x,
        );
        c = mix(top, bottom, f.y);
    } else {
        let base = vec2<i32>(floor(s));
        let r = i32(pd.blur.w);
        if r == 0 {
            c = load_cov(pd, base);
        } else {
            let dir = vec2<i32>(pd.blur.xy);
            let k = 0.5 / pd.blur.z;
            var acc = 0.0;
            for (var i = -r; i <= r; i++) {
                acc += bell(f32(i) * k) * load_cov(pd, base + dir * i);
            }
            c = acc * pd.value.z;
        }
    }
    var v = clamp(pd.value.x + pd.value.y * c, 0.0, 1.0);
    if pd.mode.x == 3u {
        v = abs(textureLoad(t_under, vec2<i32>(floor(in.pos.xy)), 0).x - v);
    }
    return vec4<f32>(v, 0.0, 0.0, 1.0);
}
