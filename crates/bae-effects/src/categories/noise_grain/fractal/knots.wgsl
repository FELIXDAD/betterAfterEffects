// Turbulent Noise's lattice (AE 26.2.1: 16-bit renders fit it to 1e-5): Perlin's
// gradient noise, half a unit vector at each point of a lattice in space.
// Evolution goes along its third axis, a point every turn.

// How much of the next point there is at t, by Noise Type. Block takes one
// corner of each cell.
fn ease(t: vec2<f32>) -> vec2<f32> {
    if u.noise_type == 3u { return t * t * (3.0 - 2.0 * t); }
    if u.noise_type == 4u { return t * t * t * (t * (6.0 * t - 15.0) + 10.0); }
    return select(t, vec2<f32>(0.0), u.noise_type == 1u);
}

// What the lattice points of two planes add between them, at `depth` past the
// first: at a distance d from here, x + dot(y as two numbers, d).
fn knot(cell: vec2<i32>, plane: i32, depth: f32, seed: u32) -> vec2<u32> {
    let mixed = (bitcast<u32>(cell.x) * 747796405u) ^ (bitcast<u32>(cell.y) * 2891336453u);
    let planes = bitcast<vec2<u32>>(vec2<i32>(plane, plane + 1)) * 0x9e3779b9u + seed;
    let h = hash_values(vec4<u32>(planes, planes ^ vec2<u32>(0x68e31da4u)) ^ vec4<u32>(mixed));
    let z = 2.0 * h.xy - 1.0;
    let r = 0.5 * sqrt(1.0 - z * z);
    let turn = 6.2831853 * h.zw;
    let here = vec3<f32>(0.5 * z.x * depth, r.x * cos(turn.x), r.x * sin(turn.x));
    let next = vec3<f32>(0.5 * z.y * (depth - 1.0), r.y * cos(turn.y), r.y * sin(turn.y));
    let sum = mix(here, next, ease(vec2<f32>(depth)).x);
    return vec2<u32>(bitcast<u32>(sum.x), pack2x16snorm(sum.yz));
}
