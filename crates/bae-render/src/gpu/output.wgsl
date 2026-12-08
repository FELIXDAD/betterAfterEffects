// Working buffer (premultiplied float) -> output image: 8-bit (PNG / TIFF
// export, agent screenshots, thumbnails) or float (EXR export). Values are the
// working space's encoded values, so no transfer function is applied here
// (colour conversion is workstream 06).

struct Params {
    // Background (straight RGB) for mode 2; w: a viewer's exposure in stops.
    bg: vec4<f32>,
    // x: 0 premultiplied, 1 straight alpha, 2 over the background (opaque),
    // 3 straight colour without alpha (opaque), 4 alpha as grey (opaque).
    // y: 1 = float target: keep colour outside [0, alpha] (32-bpc super-whites).
    // z: a viewer's channel (0 RGB, 1 red, 2 green, 3 blue, 4 alpha, 5 RGB
    // straight); w: 1 = colorize the channel.
    mode: vec4<u32>,
    // Export Crop: xy is added to the output pixel to find the source pixel;
    // zw > 0: the source size, pixels outside it are transparent.
    src: vec4<i32>,
    // Independent preview steps and origin, in working texels. Zero for exact copies.
    sampling: vec4f,
}

@group(0) @binding(0) var t_in: texture_2d<f32>;
@group(0) @binding(1) var<uniform> params: Params;

@vertex
fn vs_full(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    // One triangle covering the viewport.
    let uv = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs_out(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<i32>(floor(pos.xy)) + params.src.xy;
    var size = vec2<i32>(textureDimensions(t_in));
    if params.src.z > 0 {
        size = min(size, params.src.zw);
    }
    var c = vec4<f32>(0.0);
    if params.sampling.x > 0.0 {
        let lo = floor(pos.xy) * params.sampling.xy + params.sampling.zw;
        let hi = lo + params.sampling.xy;
        let start = max(vec2i(floor(lo)), vec2i(0));
        let end = min(vec2i(ceil(hi)), size);
        for (var y = start.y; y < end.y; y++) {
            let wy = min(hi.y, f32(y + 1)) - max(lo.y, f32(y));
            for (var x = start.x; x < end.x; x++) {
                let wx = min(hi.x, f32(x + 1)) - max(lo.x, f32(x));
                c += wx * wy * textureLoad(t_in, vec2i(x, y), 0);
            }
        }
        c /= params.sampling.x * params.sampling.y;
    } else if all(p >= vec2<i32>(0)) && all(p < size) {
        c = textureLoad(t_in, p, 0);
    }
    if params.mode.y == 0u {
        c.a = clamp(c.a, 0.0, 1.0);
    }
    // Viewer display (AE Exposure, Show Channel): never in exports.
    if params.bg.w != 0.0 {
        c = vec4<f32>(c.rgb * exp2(params.bg.w), c.a);
    }
    let ch = params.mode.z;
    if ch >= 1u && ch <= 3u {
        let v = c[ch - 1u];
        var tint = vec3<f32>(1.0);
        if params.mode.w == 1u {
            tint = vec3<f32>(f32(ch == 1u), f32(ch == 2u), f32(ch == 3u));
        }
        c = vec4<f32>(tint * v, 1.0);
    } else if ch == 4u {
        c = vec4<f32>(vec3<f32>(c.a), 1.0);
    } else if ch == 5u {
        if c.a > 0.0 {
            c = vec4<f32>(c.rgb / c.a, 1.0);
        } else {
            c = vec4<f32>(0.0, 0.0, 0.0, 1.0);
        }
    }
    // Viewer display colour management (display_color.rs; the plain
    // pipeline's hook returns the values as they are): RGB views only.
    if ch == 0u || ch == 5u {
        c = display_color(c);
    }
    // Clamp after alpha conversion. A premultiplied HDR highlight can exceed alpha.
    switch params.mode.x {
        case 1u: {
            if c.a > 0.0 {
                c = vec4<f32>(c.rgb / c.a, c.a);
            } else {
                c = vec4<f32>(0.0);
            }
        }
        case 2u: {
            c = vec4<f32>(c.rgb + (1.0 - c.a) * params.bg.rgb, 1.0);
        }
        case 3u: {
            if c.a > 0.0 {
                c = vec4<f32>(c.rgb / c.a, 1.0);
            } else {
                c = vec4<f32>(0.0, 0.0, 0.0, 1.0);
            }
        }
        case 4u: {
            c = vec4<f32>(vec3<f32>(c.a), 1.0);
        }
        default: {}
    }
    // Resolve halfway values before the adapter's UNORM conversion.
    if params.mode.y == 0u {
        return floor(saturate(c) * 255.0 + 0.5) / 255.0;
    }
    return c;
}
