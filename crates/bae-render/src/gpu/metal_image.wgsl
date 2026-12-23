// Affine RGBA images without masks or layer intersections, on Apple's
// tile-based GPUs. The fragments read the constants of their draw themselves:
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
    k: f32, // coverage and opacity
}

fn image_px(in: ImageVertex) -> ImagePixel {
    var out: ImagePixel;
    if CLIPPED {
        let clip = draws[in.draw].matte;
        if any(in.pos.xy < clip.xy) || any(in.pos.xy >= clip.zw) {
            return out;
        }
    }
    let u = in.uv;
    let rect = draws[in.draw].rect;
    let sampling = draws[in.draw].src; // inverse image size, edge scale
    let straight = (draws[in.draw].mode.y & FLAG_STRAIGHT) != 0u;
    var scale = vec2<f32>(1.0);
    if SHRUNK {
        scale = min(sampling.zw, scale);
    }
    let dl = (u - rect.xy) * scale;
    let dr = (rect.zw - u) * scale;
    let coverage = clamp(min(dl, vec2<f32>(0.5)) + min(dr, vec2<f32>(0.5)), vec2<f32>(0.0), vec2<f32>(1.0));
    var src: vec4<f32>;
    var k = coverage.x * coverage.y;
    // Source texels per target pixel.
    let widths = 1.0 / sampling.zw;
    if SHRUNK && any(widths > vec2<f32>(1.0)) {
        // The box already weighs the layer's edge.
        src = area_sample(u, widths, rect, sampling.xy, straight, false);
        k = 1.0;
    } else {
        let lo = rect.xy + 0.5;
        let hi = max(rect.zw - 0.5, lo);
        src = src_linear(clamp(u, lo, hi), rect.zw, sampling.xy);
    }
    out.light = src.rgb;
    if straight {
        src = vec4<f32>(src.rgb * src.a, src.a);
    }
    out.src = src;
    out.k = k * draws[in.draw].tgt.z;
    return out;
}

// Normal and Screen: the fixed function blends.
@fragment
fn fs_image(in: ImageVertex) -> @location(0) vec4<f32> {
    let px = image_px(in);
    return px.src * px.k;
}

// The modes the shader blends.
@fragment
fn fs_image_mode(in: ImageVertex) -> @location(0) vec4<f32> {
    let px = image_px(in);
    return over_backdrop(draws[in.draw], in.pos.xy, px.src * px.k, px.light, px.k);
}

// Source-over, premultiplied affine images at or above native size for
// the entire shutter. Keep the sample order and edge ramp of layer_px.
@fragment
fn fs_motion_image(in: VsOut) -> @location(0) vec4<f32> {
    let d = draws[in.draw];
    let p = vec3<f32>(in.pos.xy, 1.0);
    let lo = d.rect.xy + 0.5;
    let hi = max(d.rect.zw - 0.5, lo);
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
            acc += src_linear(clamp(u, lo, hi), d.rect.zw, d.src.xy) * k;
        }
    }
    return (acc / f32(d.extra.z)) * d.tgt.z;
}
