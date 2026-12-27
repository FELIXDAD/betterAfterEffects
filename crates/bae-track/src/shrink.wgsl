// The brightness of a part of a picture, whole pixels averaged into larger ones, for
// `worker/mask.rs` to read.
struct Area {
    // In pixels of the picture, all of it inside.
    corner: vec2u,
    // In larger ones, `factor` by `factor` of the picture's each.
    size: vec2u,
    factor: u32,
    field: u32,
}
@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var<uniform> area: Area;
@group(0) @binding(2) var<storage, read_write> light: array<f32>;

// Missing scan lines are filled in from the lines next to them, of the same field.
fn pixel(at: vec2u) -> vec3f {
    let last = textureDimensions(picture).y - 1u;
    if area.field == 0u || at.y % 2u == area.field - 1u || last == 0u {
        return textureLoad(picture, at, 0).rgb;
    }
    let above = select(at.y - 1u, 1u, at.y == 0u);
    let below = select(at.y + 1u, last - 1u, at.y == last);
    return 0.5 * (textureLoad(picture, vec2u(at.x, above), 0).rgb + textureLoad(picture, vec2u(at.x, below), 0).rgb);
}

@compute @workgroup_size(8, 8)
fn shrink(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= area.size) {
        return;
    }
    let corner = area.corner + id.xy * area.factor;
    var sum = vec3f(0.);
    for (var y = 0u; y < area.factor; y++) {
        for (var x = 0u; x < area.factor; x++) {
            sum += pixel(corner + vec2u(x, y));
        }
    }
    let count = f32(area.factor * area.factor);
    light[id.y * area.size.x + id.x] = dot(sum, vec3f(0.2126, 0.7152, 0.0722)) / count;
}
