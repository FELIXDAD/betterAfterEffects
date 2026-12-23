@compute @workgroup_size(8,8)
fn dust_scratches(@builtin(global_invocation_id) id: vec3<u32>) {
    rank_pixel(frame.target_rect.min + vec2<i32>(id.xy), params.threshold, true);
}

@compute @workgroup_size(16,16)
fn dust_scratches_wide(
    @builtin(global_invocation_id) id: vec3<u32>,
    @builtin(workgroup_id) tile: vec3<u32>,
    @builtin(local_invocation_index) lane: u32,
) {
    rank_tile(id, tile, lane, params.threshold, true);
}
