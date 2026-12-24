struct Sampled {
    images: array<FxImage,5>,
    roi: vec4i,
    layer: vec4i,
    presence: u32,
    stage: u32,
    index: u32,
    store: u32,
    scale: f32,
    time: f32,
    fps: f32,
    pad: f32,
    values: array<vec4f,233>,
}
@group(0) @binding(0) var<uniform> u: Sampled;
@group(0) @binding(1) var input_tex: texture_2d<f32>;
@group(0) @binding(2) var map_a: texture_2d<f32>;
@group(0) @binding(3) var map_b: texture_2d<f32>;
@group(0) @binding(4) var map_c: texture_2d<f32>;
@group(0) @binding(5) var map_d: texture_2d<f32>;
@group(0) @binding(6) var out_tex: texture_storage_2d<WORKING_FORMAT, write>;
fn value(id: u32) -> f32 { return u.values[id].x; }
fn enabled(id: u32) -> bool { return value(id) != 0.0; }
fn has(i:u32) -> bool { return (u.presence & (1u << i)) != 0u; }
fn src(p:vec2f) -> vec4f { return fx_bilinear(input_tex,u.images[0],p,true); }
fn aux_a(p:vec2f) -> vec4f { return fx_bilinear(map_a,u.images[1],p,true); }
fn aux_b(p:vec2f) -> vec4f { return fx_bilinear(map_b,u.images[2],p,true); }
fn aux_c(p:vec2f) -> vec4f { return fx_bilinear(map_c,u.images[3],p,true); }
// Of a map made by cc_map.wgsl, whose edge pixels go on outside the layer.
fn cc_height(p: vec2f) -> f32 {
    let q = clamp(p, vec2f(u.layer.xy) + 0.5, vec2f(u.layer.zw) - 0.5);
    return fx_sample(map_a, u.images[1], q, false).r;
}
// The highest and the lowest of a pixel, the one before and the one above, and how much of
// the way between them is over `level`: the edge where the CC effects cut a surface.
fn cc_heights(p: vec2f) -> vec2f {
    let h = vec3f(cc_height(p), cc_height(p - vec2f(1.0, 0.0)), cc_height(p - vec2f(0.0, 1.0)));
    return vec2f(max(h.x, max(h.y, h.z)), min(h.x, min(h.y, h.z)));
}
fn cc_over(h: vec2f, level: f32) -> f32 {
    if h.x <= level { return 0.0; }
    return saturate((h.x - level) / max(h.x - h.y, 1e-6));
}
fn gray(x:f32) -> vec4f { return vec4f(vec3f(x),1.0); }
// Cut off as the depth asks; `main` rounds.
fn output(rgb:vec3f, alpha:f32) -> vec4f { return fx_output(rgb,alpha,u32(u.store == 1u)); }
@compute @workgroup_size(8,8)
fn main(@builtin(global_invocation_id) id:vec3u) {
    let xy = u.roi.xy + vec2i(id.xy);
    if any(xy >= u.roi.zw) { return; }
    let c = evaluate(vec2f(xy)+0.5);
    textureStore(out_tex, vec2i(id.xy), fx_stored(c, max(u.store, 1u)));
}
