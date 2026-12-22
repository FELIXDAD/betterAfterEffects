// Affine RGBA images without masks or layer intersections.
// Compute the sampling footprint once per vertex and pass the small draw
// constants directly to the fragment stage on Apple's tile-based GPU.
struct ImageVertex {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>, // source texels
    @location(1) @interpolate(flat) rect: vec4<f32>,
    @location(2) @interpolate(flat) sampling: vec4<f32>, // inverse image size, edge scale
    @location(4) @interpolate(flat) clip: vec4<f32>,
    @location(5) @interpolate(flat) opacity: f32,
    @location(6) @interpolate(flat) straight: u32,
    @location(7) @interpolate(flat) widths: vec2<f32>, // source texels per target pixel
    @location(8) @interpolate(flat) draw: u32,
}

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
    out.rect = d.rect;
    out.sampling = vec4<f32>(d.src.xy, min(d.src.zw, vec2<f32>(1.0)));
    out.opacity = d.tgt.z;
    out.widths = 1.0 / d.src.zw;
    out.straight = d.mode.y & FLAG_STRAIGHT;
    out.clip = d.matte;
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
    if any(in.pos.xy < in.clip.xy) || any(in.pos.xy >= in.clip.zw) {
        return out;
    }
    let u = in.uv;
    let scale = in.sampling.zw;
    let dl = (u - in.rect.xy) * scale;
    let dr = (in.rect.zw - u) * scale;
    let coverage = clamp(min(dl, vec2<f32>(0.5)) + min(dr, vec2<f32>(0.5)), vec2<f32>(0.0), vec2<f32>(1.0));
    let lo = in.rect.xy + 0.5;
    let hi = max(in.rect.zw - 0.5, lo);
    var src: vec4<f32>;
    var k = coverage.x * coverage.y;
    if all(in.widths <= vec2<f32>(1.0)) {
        src = textureSampleLevel(t_src, s_linear, clamp(u, lo, hi) * in.sampling.xy, 0.0);
    } else {
        // The box already weighs the layer's edge.
        src = area_sample(u, in.widths, in.rect, in.sampling.xy, in.straight != 0u, false);
        k = 1.0;
    }
    out.light = src.rgb;
    if in.straight != 0u {
        src = vec4<f32>(src.rgb * src.a, src.a);
    }
    out.src = src;
    out.k = k * in.opacity;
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
            acc += textureSampleLevel(t_src, s_linear, clamp(u, lo, hi) * d.src.xy, 0.0) * k;
        }
    }
    return (acc / f32(d.extra.z)) * d.tgt.z;
}
