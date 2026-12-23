// Works out every lattice value the octaves of a frame read, each once.
struct Cells {
    evolution: Evolution,
    grids: u32,
    total: u32,
    noise_type: u32,
    // First cell, cells in a row, and where the grid starts in `values`.
    grid: array<vec4<i32>, 40>,
    // Turbulent Noise: its plane of the lattice, and how far past it (bits).
    plane: array<vec4<i32>, 40>,
}

@group(0) @binding(0) var<uniform> u: Cells;
@group(0) @binding(1) var<storage, read_write> values: array<CELL>;

@compute @workgroup_size(64)
fn fill(@builtin(global_invocation_id) id: vec3<u32>) {
    let n = id.y * ROW + id.x;
    if n >= u.total { return; }
    // Most cells are in the last grids.
    var k = u.grids - 1u;
    while u32(u.grid[k].w) > n { k--; }
    let g = u.grid[k];
    let i = i32(n) - g.w;
    values[n] = cell_value(g.xy + vec2<i32>(i % g.z, i / g.z), u.plane[k]);
}
