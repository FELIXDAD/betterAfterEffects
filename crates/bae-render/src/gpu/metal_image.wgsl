// Affine RGBA images without masks or layer intersections, on Apple's
// tile-based GPUs. The fragments read the constants of their layer themselves:
// each vec4 handed down from the vertices costs as much as sampling the image.
struct ImageVertex {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>, // source texels
    @location(1) @interpolate(flat) draw: u32,
}

// Whether the quad reaches out of the region its layer is drawn in, and
// whether the layer is drawn smaller than its image: most are neither.
override CLIPPED: bool = true;
override SHRUNK: bool = true;

@vertex
fn vs_image(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> ImageVertex {
    let d = draws[ii];
    let right = vi == 1u || vi == 4u || vi == 5u;
    let bottom = vi == 2u || vi == 3u || vi == 5u;
    let corner = vec3<f32>(select(d.quad.x, d.quad.z, right), select(d.quad.y, d.quad.w, bottom), 1.0);
    let t = vec2<f32>(dot(d.fwd_x.xyz, corner), dot(d.fwd_y.xyz, corner));
    var out: ImageVertex;
    out.pos = vec4<f32>(t.x / d.tgt.x * 2.0 - 1.0, 1.0 - t.y / d.tgt.y * 2.0, 0.5, 1.0);
    out.uv = corner.xy;
    out.draw = ii;
    return out;
}

struct ImagePixel {
    src: vec4<f32>, // premultiplied
    light: vec3<f32>, // the raw colour
    k: f32, // coverage
}

// `rect`: the content in source texels, at least one each way. `sampling`:
// inverse image size, edge scale.
fn image_px(u: vec2<f32>, rect: vec4<f32>, sampling: vec4<f32>, kept: Kept) -> ImagePixel {
    var out: ImagePixel;
    var src: vec4<f32>;
    // Source texels per target pixel.
    let widths = 1.0 / sampling.zw;
    if SHRUNK && any(widths > vec2<f32>(1.0)) {
        // The box already weighs the layer's edge.
        src = area_sample(u, widths, rect, sampling.xy, kept, false);
        out.k = 1.0;
    } else {
        // (One side of the two is always half a texel and more away.)
        let coverage = saturate(min(u - rect.xy, rect.zw - u) + 0.5);
        out.k = whole(coverage.x * coverage.y);
        let lo = rect.xy + 0.5;
        let hi = max(rect.zw - 0.5, lo);
        src = src_linear(clamp(u, lo, hi), rect.zw, sampling.xy, kept);
    }
    src.a = whole(src.a);
    out.light = src.rgb;
    // (As `select(1.0, src.a, straight)` the last bit of some 32-bit pixels is
    // rounded unlike before.)
    if kept.straight && !KEPT {
        src = vec4<f32>(src.rgb * src.a, src.a);
    }
    out.src = src;
    return out;
}

// Several layers of one image in one draw. (The order of these reads, like the
// opacity of `one_px`, decides how the compiler rounds the last bit of 32-bit
// pixels: both give the same.)
fn batch_px(in: ImageVertex) -> ImagePixel {
    if CLIPPED {
        let clip = draws[in.draw].matte;
        if any(in.pos.xy < clip.xy) || any(in.pos.xy >= clip.zw) {
            return ImagePixel();
        }
    }
    let rect = draws[in.draw].rect;
    let sampling = draws[in.draw].src;
    var kept: Kept;
    kept.straight = (draws[in.draw].mode.y & FLAG_STRAIGHT) != 0u;
    if KEPT { kept.at = vec2<i32>(draws[in.draw].color.xy); }
    var px = image_px(in.uv, rect, sampling, kept);
    px.k *= draws[in.draw].tgt.z;
    return px;
}

// Normal and Screen: the fixed function blends.
@fragment
fn fs_image(in: ImageVertex) -> @location(0) vec4<f32> {
    let px = batch_px(in);
    return px.src * px.k;
}

// The modes the shader blends.
@fragment
fn fs_image_mode(in: ImageVertex) -> @location(0) vec4<f32> {
    let px = batch_px(in);
    return over_backdrop(draws[in.draw], in.pos.xy, px.src * px.k, px.light, px.k);
}

// A layer in a draw of its own. The GPU has its constants in registers and
// works out once what depends on nothing else: fragments that read a single
// one of them from `draws` take a quarter longer.
struct OneImage {
    rect: vec4<f32>,
    sampling: vec4<f32>,
    // What `over_backdrop` reads of a `Draw`.
    mode: vec4<u32>,
    opacity: f32,
    straight: u32, // 0 or 1
    levels: f32,
    gamma: f32,
    origin: vec2<f32>,
    // `Kept::at`.
    at: vec2<f32>,
}

var<immediate> one: OneImage;

fn one_px(in: ImageVertex) -> ImagePixel {
    var kept: Kept;
    kept.straight = one.straight != 0u;
    if KEPT { kept.at = vec2<i32>(one.at); }
    var px = image_px(in.uv, one.rect, one.sampling, kept);
    // (`>> 1u` is 0: the compiler must not know that this is the constant.)
    px.k *= bitcast<f32>(bitcast<u32>(one.opacity) ^ (one.straight >> 1u));
    return px;
}

@fragment
fn fs_one_image(in: ImageVertex) -> @location(0) vec4<f32> {
    let px = one_px(in);
    return px.src * px.k;
}

@fragment
fn fs_one_image_mode(in: ImageVertex) -> @location(0) vec4<f32> {
    let px = one_px(in);
    var d: Draw;
    d.mode = one.mode;
    d.tgt.w = one.levels;
    d.mask_val.z = one.gamma;
    d.fwd_x.w = one.origin.x;
    d.fwd_y.w = one.origin.y;
    return over_backdrop(d, in.pos.xy, px.src * px.k, px.light, px.k);
}

// Source-over, premultiplied affine images at or above native size for
// the entire shutter. Keep the sample order and edge ramp of layer_px.
@fragment
fn fs_motion_image(in: VsOut) -> @location(0) vec4<f32> {
    let d = draws[in.draw];
    let p = vec3<f32>(in.pos.xy, 1.0);
    let lo = d.rect.xy + 0.5;
    let hi = max(d.rect.zw - 0.5, lo);
    // (Straight: only of a picture as it is kept.)
    let kept = Kept(vec2<i32>(d.color.xy), (d.mode.y & FLAG_STRAIGHT) != 0u);
    var acc = vec4<f32>(0.0);
    for (var i = 0u; i < d.extra.z; i++) {
        let s = samples[d.extra.y + i];
        let u = vec2<f32>(dot(s.inv_x.xyz, p), dot(s.inv_y.xyz, p));
        let scale = s.inv_w.xy;
        let dl = (u - d.rect.xy) * scale / scale;
        let dr = (d.rect.zw - u) * scale / scale;
        let cov = clamp(min(dl, vec2<f32>(0.5)) + min(dr, vec2<f32>(0.5)), vec2<f32>(0.0), vec2<f32>(1.0));
        let k = cov.x * cov.y;
        if k > 0.0 {
            acc += src_linear(clamp(u, lo, hi), d.rect.zw, d.src.xy, kept) * k;
        }
    }
    return (acc / f32(d.extra.z)) * d.tgt.z;
}
