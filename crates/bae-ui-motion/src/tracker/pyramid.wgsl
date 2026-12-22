// Smaller and smaller copies of a picture: brightness in x, opacity in y.
@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var linear: sampler;

@vertex
fn cover(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    return vec4f(f32(i & 1u) * 4. - 1., f32(i >> 1u) * 4. - 1., 0., 1.);
}
// The largest copy: whole pixels averaged down to `FINE` (`features.rs`).
@fragment
fn brightness(@builtin(position) at: vec4f) -> @location(0) vec2f {
    let size = textureDimensions(picture);
    var scale = 1u;
    while max(size.x, size.y) / scale > 2400u {
        scale *= 2u;
    }
    var c = vec4f(0.);
    for (var y = 0u; y < scale; y++) {
        for (var x = 0u; x < scale; x++) {
            c += textureLoad(picture, vec2u(at.xy) * scale + vec2u(x, y), 0);
        }
    }
    c /= f32(scale * scale);
    let light = dot(c.rgb, vec3f(0.2126, 0.7152, 0.0722));
    // About linear light: motion blurs edges evenly to both sides there, and
    // their middle stays put.
    return vec2f(light * light, c.a);
}
// 1 3 3 1 in both directions, by four samples between texels.
@fragment
fn smaller(@builtin(position) at: vec4f) -> @location(0) vec2f {
    let size = textureDimensions(picture);
    let uv = at.xy / vec2f(max(vec2u(1u), size / 2u));
    let d = 0.75 / vec2f(size);
    return 0.25 * (textureSampleLevel(picture, linear, uv - d, 0.).xy
        + textureSampleLevel(picture, linear, uv + d, 0.).xy
        + textureSampleLevel(picture, linear, uv + vec2f(d.x, -d.y), 0.).xy
        + textureSampleLevel(picture, linear, uv + vec2f(-d.x, d.y), 0.).xy);
}
