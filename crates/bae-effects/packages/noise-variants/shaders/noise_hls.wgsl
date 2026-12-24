// The noise takes a step on every quarter turn of its phase.
fn hls_phase()->f32 {
    return params.phase/90.;
}
