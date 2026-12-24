struct Arbitrary {
    image: FxImage,
    roi: vec4i,
    // How far the maps are turned, in levels.
    shift: u32,
    alpha: u32,
    store: u32,
    pad: u32,
    // Five maps of 256 bytes: of all three colours, of red, green, blue and alpha.
    maps: array<vec4u, 80>,
}
@group(0) @binding(0) var<uniform> u: Arbitrary;
@group(0) @binding(1) var input_tex: texture_2d<f32>;
@group(0) @binding(2) var out_tex: texture_storage_2d<WORKING_FORMAT, write>;

fn mapped(map: u32, level: u32) -> u32 {
    let at = map * 256u + level;
    return (u.maps[at / 16u][(at / 4u) % 4u] >> (8u * (at % 4u))) & 255u;
}
fn level(v: f32) -> u32 { return u32(floor(saturate(v) * 255.0 + 0.5)); }
fn changed(v: f32, map: u32) -> f32 {
    return f32(mapped(map, mapped(0u, (level(v) + u.shift) & 255u))) / 255.0;
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    let p = u.roi.xy + vec2i(id.xy);
    if any(p >= u.roi.zw) { return; }
    let c = fx_bilinear(input_tex, u.image, vec2f(p) + 0.5, true);
    let rgb = vec3f(changed(c.r, 1u), changed(c.g, 2u), changed(c.b, 3u));
    var a = c.a;
    if u.alpha != 0u {
        a = f32(mapped(4u, (level(c.a) + u.shift) & 255u)) / 255.0;
    }
    textureStore(out_tex, vec2i(id.xy), fx_stored(vec4f(rgb * a, a), u.store));
}
