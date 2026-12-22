// Depth of field of one 3D layer (graph::DepthBlurNode). The layer, drawn
// alone, is blurred per pixel by the circle of confusion of its plane: the
// plane's 1 / depth is affine on screen, and the blur's diameter at depth z is
// coc · |1 − focus / z| (`graph::lens`). The blur gathers the layer over the
// camera's iris (a polygon of AE's blade count, rounded, turned and stretched)
// with brighter highlights and rim: small blurs over every texel of it by the
// part of the texel inside, others at points spread over it. Large blurs gather a prefiltered
// reduced copy (`fs_down`) and are resolved against the sharp layer
// (`fs_resolve`) so in-focus parts stay exact.

struct Img {
    // Covered region in space pixels (x0, y0, x1, y1).
    rect: vec4<f32>,
    // Space pixels per texel, 1 / texture width, 1 / texture height.
    info: vec4<f32>,
}

struct Params {
    // Output texel (0, 0)'s corner in space pixels, space pixels per texel,
    // reduction of the gathered copy (1: none).
    origin: vec2<f32>,
    scale: f32,
    reduction: f32,
    // 1 / depth = plane.x · x + plane.y · y + plane.z; plane.w: focus depth.
    plane: vec4<f32>,
    // Diameter far away of the blur's circle around the polygon and its
    // largest radius (space pixels), blades, rotation (radians).
    lens: vec4<f32>,
    // Roundness 0–1, aspect ratio, diffraction fringe 0–5.
    iris: vec4<f32>,
    // Highlight gain, threshold 0–1, saturation 0–1.
    light: vec4<f32>,
    src: Img,
    low: Img,
}

@group(0) @binding(0) var<uniform> u: Params;
@group(0) @binding(1) var t_src: texture_2d<f32>;
@group(0) @binding(2) var t_low: texture_2d<f32>;
@group(0) @binding(3) var s_linear: sampler;

@vertex
fn vs_full(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    // One triangle covering the viewport.
    let uv = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
}

// Premultiplied colour of `t` at space point `q` (transparent outside it).
fn fetch(t: texture_2d<f32>, img: Img, q: vec2<f32>) -> vec4<f32> {
    if any(q < img.rect.xy) || any(q > img.rect.zw) {
        return vec4<f32>(0.0);
    }
    let uv = (q - img.rect.xy) / img.info.x * img.info.yz;
    return textureSampleLevel(t, s_linear, uv, 0.0);
}

// Blur radius in space pixels at space point `q`.
fn radius(q: vec2<f32>) -> f32 {
    let inv_depth = dot(u.plane.xy, q) + u.plane.z;
    if inv_depth <= 0.0 {
        return u.lens.y;
    }
    return min(0.5 * u.lens.x * abs(1.0 - u.plane.w * inv_depth), u.lens.y);
}

// Highlights above the threshold get brighter (gain) and keep or lose their
// colour (saturation), as AE's camera Highlight options.
fn highlight(c: vec4<f32>) -> vec4<f32> {
    if u.light.x <= 0.0 {
        return c;
    }
    let luma = dot(c.rgb, vec3<f32>(0.299, 0.587, 0.114));
    let over = max(luma - u.light.y * c.a, 0.0);
    let tint = mix(vec3<f32>(1.0), c.rgb / max(luma, 1e-4), u.light.z);
    return vec4<f32>(c.rgb + over * u.light.x * tint, c.a);
}

// The angle of direction `angle` from the middle of its side of the iris: a
// polygon whose first corner points down, turned by the rotation (AE).
fn from_middle(angle: f32) -> f32 {
    let side = 6.2831853 / u.lens.z;
    return (fract((angle - 1.5707963 - u.lens.w) / side) - 0.5) * side;
}

// How far out the iris reaches there, of its corners' distance: Roundness
// moves the sides out to the circle.
fn outline(away: f32) -> f32 {
    return mix(cos(3.1415927 / u.lens.z) / cos(away), 1.0, u.iris.x);
}

// Diffraction Fringe: a rim that much brighter than the rest (AE 26.2.1 at
// 100, 300 and 500 %).
fn rim(radial: f32) -> f32 {
    return 1.0 + select(0.0, 3.13 * pow(u.iris.z * 0.2, 6.9), radial > 0.83);
}

// The offset of tap `i` of `n` (unit radius) on a golden-angle spiral over the
// iris, stretched by the aspect ratio, and its weight.
fn iris_tap(i: u32, n: u32) -> vec3<f32> {
    let angle = f32(i) * 2.3999632;
    let radial = sqrt((f32(i) + 0.5) / f32(n));
    let edge = outline(from_middle(angle));
    let p = vec2<f32>(cos(angle), sin(angle)) * radial * edge;
    // Where the iris reaches further the taps lie further apart.
    return vec3<f32>(p.x * u.iris.y, p.y, edge * edge * rim(radial));
}

// Whether the iris is a square (also AE's Fast Rectangle, turned upright).
fn is_square() -> bool {
    return u.lens.z == 4.0 && u.iris.x == 0.0;
}

// The part of the texel at `o` inside the iris of radius `r` (texels).
fn coverage(o: vec2<f32>, r: f32) -> f32 {
    let p = vec2<f32>(o.x / u.iris.y, o.y);
    if is_square() {
        let a = u.lens.w + 0.78539816;
        let n = vec2<f32>(cos(a), sin(a));
        let across = abs(vec2<f32>(dot(p, n), dot(p, vec2<f32>(-n.y, n.x))));
        // Texels per unit across each side (the stretch).
        let unit = vec2<f32>(length(vec2<f32>(n.x / u.iris.y, n.y)), length(vec2<f32>(n.y / u.iris.y, n.x)));
        let c = clamp((r * 0.70710678 - across) / unit + 0.5, vec2<f32>(0.0), vec2<f32>(1.0));
        return c.x * c.y * rim(max(across.x, across.y) / (r * 0.70710678));
    }
    let away = select(0.0, from_middle(atan2(p.y, p.x)), any(p != vec2<f32>(0.0)));
    let middle = atan2(p.y, p.x) - away;
    let reach = r * outline(away);
    let unit = length(vec2<f32>(cos(middle) / u.iris.y, sin(middle)));
    let inside = (reach - length(p)) * mix(cos(away), 1.0, u.iris.x);
    return clamp(inside / unit + 0.5, 0.0, 1.0) * rim(length(p) / reach);
}

fn gather(t: texture_2d<f32>, img: Img, q: vec2<f32>, r: f32) -> vec4<f32> {
    let center = highlight(fetch(t, img, q));
    // The radius in the gathered image's texels.
    let texels = r / img.info.x;
    if texels < 0.5 {
        return center;
    }
    // Texels it reaches to a side.
    let upright = is_square() && abs(u.lens.w - 0.78539816) < 1e-4;
    let far = texels * select(max(u.iris.y, 1.0), 0.70710678, upright);
    let reach = i32(ceil(far - 0.5));
    if reach <= 3 {
        var sum = vec4<f32>(0.0);
        var norm = 0.0;
        for (var y = -reach; y <= reach; y++) {
            for (var x = -reach; x <= reach; x++) {
                let o = vec2<f32>(f32(x), f32(y));
                let w = coverage(o, texels);
                if w > 0.0 {
                    sum += highlight(fetch(t, img, q + o * img.info.x)) * w;
                    norm += w;
                }
            }
        }
        return sum / max(norm, 1e-6);
    }
    let n = u32(clamp(ceil(texels * 6.0), 24.0, 64.0));
    var sum = center;
    var norm = 1.0;
    for (var i = 0u; i < n; i++) {
        let tap = iris_tap(i, n);
        sum += highlight(fetch(t, img, q + tap.xy * r)) * tap.z;
        norm += tap.z;
    }
    return sum / norm;
}

// Prefiltered reduced copy: the box of source texels each output texel
// covers. `pos` is the output texel's centre (the fragment position).
fn down(pos: vec2<f32>) -> vec4<f32> {
    let q = u.origin + pos * u.scale;
    let d = 0.25 * u.scale;
    return 0.25 * (fetch(t_src, u.src, q + vec2<f32>(-d, -d)) + fetch(t_src, u.src, q + vec2<f32>(d, -d))
        + fetch(t_src, u.src, q + vec2<f32>(-d, d)) + fetch(t_src, u.src, q + vec2<f32>(d, d)));
}

// The blur at the output's resolution, gathering `t_src`.
fn gather_at(pos: vec2<f32>) -> vec4<f32> {
    let q = u.origin + pos * u.scale;
    return gather(t_src, u.src, q, radius(q));
}

// Full resolution: the sharp layer where the blur is under a reduced texel,
// the gathered reduced copy where it is larger.
fn resolve(pos: vec2<f32>) -> vec4<f32> {
    let q = u.origin + pos * u.scale;
    let r = radius(q);
    let sharp = fetch(t_src, u.src, q);
    let blurred = fetch(t_low, u.low, q);
    let k = clamp((r - 0.5 * u.scale) / max(u.reduction * u.scale, 1e-4), 0.0, 1.0);
    return mix(sharp, blurred, k);
}

@fragment
fn fs_down(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    return down(pos.xy);
}

@fragment
fn fs_gather(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    return gather_at(pos.xy);
}

@fragment
fn fs_resolve(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    return resolve(pos.xy);
}
