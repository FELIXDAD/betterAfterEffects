// Wave World's height map. `map_a` has how high the water and the ground are on the nodes of a
// grid, with one more all around; between them a cubic curve goes through the four nearest.
fn along(f: f32) -> vec4f {
    let a = f + 1.0;
    let b = f - 1.0;
    let c = f - 2.0;
    return vec4f(f * b * c / -6.0, a * b * c / 2.0, a * f * c / -2.0, a * f * b / 6.0);
}
fn evaluate(pixel: vec2f) -> vec4f {
    let size = max(vec2f(1.0), vec2f(u.layer.zw - u.layer.xy));
    let p = (pixel - vec2f(u.layer.xy)) / size;
    if any(p < vec2f(0.0)) || any(p >= vec2f(1.0)) { return vec4f(0.0); }
    let nodes = vec2i(vec2u(u.stage, u.index)) - 2;
    let at = p * vec2f(nodes - 1);
    let node = clamp(vec2i(floor(at)), vec2i(0), nodes - 2);
    let across = along(at.x - f32(node.x));
    let down = along(at.y - f32(node.y));
    var level = vec2f(0.0);
    for (var y = 0; y < 4; y++) {
        var row = vec2f(0.0);
        for (var x = 0; x < 4; x++) {
            row += across[x] * textureLoad(map_a, node + vec2i(x, y), 0).rg;
        }
        level += down[y] * row;
    }
    let contrast = value(12u);
    let x = 200.0 * contrast * contrast * contrast * (value(10u) - 0.5 + level.x);
    let bent = 0.5 + 0.5 * sign(x) * pow(abs(x), value(14u));
    // (AE leaves off what is less than a step of 8 bits.)
    let grey = floor(saturate(bent) * 255.0 + 0.001) / 255.0;
    var alpha = 1.0;
    if value(16u) == 2.0 {
        // Clear where there is no water, and the clearer the less there is.
        alpha = saturate((level.x - level.y) / max(5.0 * value(18u), 1e-6));
    }
    return output(vec3f(grey), alpha);
}
