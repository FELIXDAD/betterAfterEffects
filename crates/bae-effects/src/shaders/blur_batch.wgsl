// Batched blur kernels: one dispatch for many instances writing into one
// destination texture. Appended to blur.wgsl with its uniform `u` and its
// texture `src` removed, every `u.` read as `batch[inst].` and every source
// load from `srcs[slot]`, so the single kernels keep their own bindings.
//
// `srcs`: the dispatch's source textures (unused slots repeat the first);
// `batch`: each instance's parameters; `table`: its (first workgroup,
// workgroups along x, workgroups along y, source slot), in order.
@group(0) @binding(1) var srcs: binding_array<texture_2d<f32>, 64>;
@group(0) @binding(3) var<storage, read> batch: array<Params>;
@group(0) @binding(4) var<storage, read> table: array<vec4<u32>>;

// This workgroup's instance and its source.
var<private> inst: u32;
var<private> slot: u32;

// Finds this workgroup's instance (sets `inst` and `slot`): its workgroup id there,
// z = 1 past the last instance.
fn batch_enter(wg: vec3<u32>) -> vec3<u32> {
    let linear = wg.y * 65535u + wg.x;
    var lo = 0u;
    var hi = arrayLength(&table);
    while (hi - lo > 1u) {
        let mid = (lo + hi) / 2u;
        if (table[mid].x <= linear) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let e = table[lo];
    let local = linear - e.x;
    if (local >= e.y * e.z) {
        return vec3<u32>(0u, 0u, 1u);
    }
    inst = lo;
    slot = e.w;
    return vec3<u32>(local % e.y, local / e.y, 0u);
}

@compute @workgroup_size(32, 4, 1)
fn conv_line_batch(
    @builtin(workgroup_id) wg: vec3<u32>,
    @builtin(local_invocation_id) lid: vec3<u32>,
) {
    let local = batch_enter(wg);
    if (local.z != 0u) {
        return;
    }
    conv_line_at(local, lid);
}

@compute @workgroup_size(8, 8, 1)
fn downsample_batch(
    @builtin(workgroup_id) wg: vec3<u32>,
    @builtin(local_invocation_id) lid: vec3<u32>,
) {
    let local = batch_enter(wg);
    if (local.z == 0u) {
        downsample_at(local.xy * 8u + lid.xy);
    }
}

@compute @workgroup_size(8, 8, 1)
fn upsample_batch(
    @builtin(workgroup_id) wg: vec3<u32>,
    @builtin(local_invocation_id) lid: vec3<u32>,
) {
    let local = batch_enter(wg);
    if (local.z == 0u) {
        upsample_at(local.xy * 8u + lid.xy);
    }
}

@compute @workgroup_size(64, 1, 1)
fn box_line_batch(
    @builtin(workgroup_id) wg: vec3<u32>,
    @builtin(local_invocation_id) lid: vec3<u32>,
) {
    let local = batch_enter(wg);
    if (local.z == 0u) {
        box_line_at(vec2<u32>(local.x * 64u + lid.x, local.y));
    }
}
