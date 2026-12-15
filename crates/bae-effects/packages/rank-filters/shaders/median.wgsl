@compute @workgroup_size(8,8)
fn median(@builtin(global_invocation_id) id: vec3<u32>) {
    rank_pixel(frame.target_rect.min + vec2<i32>(id.xy), 0.0, false);
}

// Median (Legacy): AE 26.2 takes the median of the window's pixels inside the
// layer only (Median repeats edge pixels).
@compute @workgroup_size(8,8)
fn median_inside(@builtin(global_invocation_id) id: vec3<u32>) {
    rank_pixel(frame.target_rect.min + vec2<i32>(id.xy), 0.0, true);
}
