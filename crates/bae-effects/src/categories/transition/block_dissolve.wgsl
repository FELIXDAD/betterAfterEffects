// Block Dissolve, as AE 26.2.1 (docs/spec/ae/_parts/effects--fx-b.md): which
// blocks are gone at a completion, and the picture through that.
struct Blocks {
    src: vec4<i32>,
    mask: vec4<i32>,
    out: vec4<i32>,
    // The layer's top left, and a block's size as AE has it: how much of one a
    // pixel is, in 1/65536.
    origin: vec2<i32>,
    pixel: vec2<i32>,
    // Blocks in a row and in a column, one more around them.
    grid: vec2<i32>,
    // The blocks gone so far.
    gone: u32,
    soft: u32,
    store: u32,
}

@group(0) @binding(0) var<uniform> u: Blocks;
@group(0) @binding(1) var src: texture_2d<f32>;
@group(0) @binding(2) var mask: texture_2d<f32>;
@group(0) @binding(3) var dst: texture_storage_2d<WORKING_FORMAT, write>;
// When each block goes, 0 the first.
@group(0) @binding(4) var<storage, read> ranks: array<u32>;

fn there(block: vec2<i32>) -> f32 {
    let b = block % u.grid;
    return select(0.0, 1.0, ranks[b.y * u.grid.x + b.x] >= u.gone);
}

fn blocks(p: vec2<i32>) -> f32 {
    let q = max(p - u.origin, vec2<i32>(0)) * u.pixel;
    if u.soft == 0u { return there((q >> vec2<u32>(16u)) + 1); }
    // Between the blocks' middles.
    let m = q + 32768;
    let b = m >> vec2<u32>(16u);
    let t = vec2<f32>(m & vec2<i32>(65535)) / 65536.0;
    return mix(mix(there(b), there(b + vec2<i32>(1, 0)), t.x),
        mix(there(b + vec2<i32>(0, 1)), there(b + 1), t.x), t.y);
}

// The mask itself, to be feathered.
@compute @workgroup_size(8, 8)
fn cover(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = u.out.xy + vec2<i32>(id.xy);
    if any(p >= u.out.zw) { return; }
    textureStore(dst, vec2<i32>(id.xy), vec4<f32>(blocks(p)));
}

fn source(p: vec2<i32>) -> vec4<f32> {
    if any(p < u.src.xy) || any(p >= u.src.zw) { return vec4<f32>(0.0); }
    return textureLoad(src, p - u.src.xy, 0);
}

@compute @workgroup_size(8, 8)
fn hard(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = u.out.xy + vec2<i32>(id.xy);
    if any(p >= u.out.zw) { return; }
    textureStore(dst, vec2<i32>(id.xy), fx_stored(source(p) * blocks(p), u.store));
}

@compute @workgroup_size(8, 8)
fn feathered(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = u.out.xy + vec2<i32>(id.xy);
    if any(p >= u.out.zw) { return; }
    let q = clamp(p, u.mask.xy, u.mask.zw - 1) - u.mask.xy;
    textureStore(dst, vec2<i32>(id.xy), fx_stored(source(p) * textureLoad(mask, q, 0).a, u.store));
}
