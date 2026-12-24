// Smear and Reshape: the layer drawn on a mesh whose places come from the lattice's nodes.
struct Params {
    input: FxImage,
    // What is drawn: its corner and its size (render-grid pixels).
    roi: vec4f,
    // The layer: its corner and its size.
    layer: vec4f,
    // From the nodes' moves to render-grid pixels.
    scale: f32,
    // The lattice's cells and the mesh's, across and down.
    cells: u32,
    mesh: u32,
    store: u32,
}

@group(0) @binding(0) var<uniform> u: Params;
@group(0) @binding(1) var src: texture_2d<f32>;
// How far each node goes.
@group(0) @binding(2) var nodes: texture_2d<f32>;

struct Drawn {
    @builtin(position) position: vec4f,
    // Where the picture is read.
    @location(0) read_at: vec2f,
    // What the layer has around its own rectangle stays.
    @location(1) @interpolate(flat) around: u32,
}

fn node(p: vec2i) -> vec2f {
    return textureLoad(nodes, clamp(p, vec2i(0), vec2i(i32(u.cells))), 0).xy;
}

// The weights of four nodes, one before to two after, for a smooth line through them.
fn weights(t: f32) -> vec4f {
    let t2 = t * t;
    let t3 = t2 * t;
    return 0.5 * vec4f(2.0 * t2 - t - t3, 2.0 - 5.0 * t2 + 3.0 * t3, t + 4.0 * t2 - 3.0 * t3, t3 - t2);
}

fn moved(at: vec2f) -> vec2f {
    let cell = floor(at);
    let x = weights(at.x - cell.x);
    let y = weights(at.y - cell.y);
    var sum = vec2f(0.0);
    for (var j = 0; j < 4; j++) {
        for (var i = 0; i < 4; i++) {
            sum += x[i] * y[j] * node(vec2i(cell) + vec2i(i - 1, j - 1));
        }
    }
    return sum;
}

// The first instance is all of the picture, the others the mesh, row by row: what is drawn
// later lies over what it meets, as in After Effects.
@vertex
fn vertex(@builtin(vertex_index) index: u32, @builtin(instance_index) row: u32) -> Drawn {
    var out: Drawn;
    var at: vec2f;
    if row == 0u {
        let corner = min(index, 3u);
        out.read_at = u.roi.xy + vec2f(vec2u(corner >> 1u, corner & 1u)) * u.roi.zw;
        out.around = 1u;
        at = out.read_at;
    } else {
        let share = vec2f(vec2u(index >> 1u, row - 1u + (index & 1u))) / f32(u.mesh);
        out.read_at = u.layer.xy + share * u.layer.zw;
        out.around = 0u;
        at = out.read_at + moved(share * f32(u.cells)) * u.scale;
    }
    let share = (at - u.roi.xy) / u.roi.zw;
    out.position = vec4f(2.0 * share.x - 1.0, 1.0 - 2.0 * share.y, 0.0, 1.0);
    return out;
}

@fragment
fn fragment(in: Drawn) -> @location(0) vec4f {
    let p = in.read_at;
    let color = fx_bilinear(src, u.input, p, false);
    if in.around == 1u && all(p >= u.layer.xy) && all(p < u.layer.xy + u.layer.zw) {
        discard;
    }
    return fx_stored(color, u.store);
}
