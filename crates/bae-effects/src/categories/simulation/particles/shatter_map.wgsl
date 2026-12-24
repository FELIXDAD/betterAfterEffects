// Which of eight colours a pixel of Shatter's custom map is: a channel is there or not.
struct Size {
    // Of the map, and of what is made of it.
    map: vec2u,
    kinds: vec2u,
}
@group(0) @binding(0) var<uniform> u: Size;
@group(0) @binding(1) var map: texture_2d<f32>;
@group(0) @binding(2) var kinds: texture_storage_2d<rgba8unorm, write>;

@compute @workgroup_size(8, 8)
fn tell(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= u.kinds) { return; }
    let at = (vec2f(id.xy) + 0.5) / vec2f(u.kinds) * vec2f(u.map);
    let c = textureLoad(map, vec2i(min(vec2u(at), u.map - 1u)), 0);
    let kind = select(0.0, 1.0, c.r > 0.5) + select(0.0, 2.0, c.g > 0.5) + select(0.0, 4.0, c.b > 0.5);
    textureStore(kinds, id.xy, vec4f(kind / 255.0, 0.0, 0.0, 1.0));
}
