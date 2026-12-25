struct Arbitrary {
    image: FxImage,
    roi: vec4i,
    store: u32,
    pad_a: u32,
    pad_b: u32,
    pad_c: u32,
    // What each level of red, green, blue and alpha becomes: 256 bytes for each.
    maps: array<vec4u, 64>,
}
@group(0) @binding(0) var<uniform> u: Arbitrary;
@group(0) @binding(1) var input_tex: texture_2d<f32>;
@group(0) @binding(2) var out_tex: texture_storage_2d<WORKING_FORMAT, write>;

fn mapped(v: f32, map: u32) -> f32 {
    let at = map * 256u + u32(floor(saturate(v) * 255.0 + 0.5));
    let four = u.maps[at / 16u][(at / 4u) % 4u];
    return f32((four >> (8u * (at % 4u))) & 255u) / 255.0;
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    let p = u.roi.xy + vec2i(id.xy);
    if any(p >= u.roi.zw) { return; }
    let c = fx_bilinear(input_tex, u.image, vec2f(p) + 0.5, true);
    let rgb = vec3f(mapped(c.r, 0u), mapped(c.g, 1u), mapped(c.b, 2u));
    let a = mapped(c.a, 3u);
    textureStore(out_tex, vec2i(id.xy), fx_stored(vec4f(rgb * a, a), u.store));
}
