// Camera Lens Blur, as AE 26.2.1 draws it: the mean over the outline of an iris. A line of the
// outline is an interval, and with running sums along the lines of the picture an interval
// costs what its two ends cost, however long it is.
struct U {
    // What is drawn, in pixels of its level: origin and size.
    drawn: vec4<i32>,
    spans: u32,
    // 1: beyond the edges the picture goes on as it is there.
    repeat: u32,
    // 1: the lines are columns.
    turned: u32,
    first: u32,
    // Of the map: radius in pixels of the first level, how far the outline of a radius of 1
    // reaches across the lines, its area, how bright the rim is.
    radius: f32,
    reach: f32,
    area: f32,
    rim: f32,
    // Of each level: origin and size (along the lines, then across), texel of its first pixel.
    levels: array<vec4<i32>, LEVELS>,
    texels: array<vec4<i32>, LEVELS>,
    // Line, first end, second end and weight of each part of the outline; of the map: the two
    // ends of an outline of radius 1 at even steps across.
    list: array<vec4<f32>, SPANS>,
}
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var picture: texture_2d<f32>;
@group(0) @binding(2) var<storage, read_write> sums: array<vec4<f32>>;

fn along(p: vec2<i32>) -> vec2<i32> { return select(p, p.yx, u.turned == 1u); }

// The sums of a line: before its first pixel, after it, and so on.
@compute @workgroup_size(LINES)
fn add_up(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = u.levels[u.first].zw;
    let line = i32(id.x);
    if line >= size.y { return; }
    let start = u.texels[u.first].z + line * (size.x + 1);
    var sum = vec4<f32>(0.0);
    sums[start] = sum;
    for (var i = 0; i < size.x; i++) {
        sum += textureLoad(picture, u.texels[u.first].xy + along(vec2<i32>(i, line)), 0);
        sums[start + i + 1] = sum;
    }
}

@group(0) @binding(3) var out: texture_storage_2d<WORKING_FORMAT, write>;
@group(0) @binding(4) var depth: texture_2d<f32>;

// The sum of a line of a level up to `x`, which may be between two pixels or beyond the ends.
fn up_to(level: u32, start: i32, x: f32) -> vec4<f32> {
    let width = u.levels[level].z;
    let i = i32(clamp(floor(x), 0.0, f32(width - 1)));
    let before = sums[start + i];
    let t = select(clamp(x - f32(i), 0.0, 1.0), x - f32(i), u.repeat == 1u);
    return before + t * (sums[start + i + 1] - before);
}

// What a stretch of line `line` between two places has in all.
fn stretch(level: u32, line: i32, ends: vec2<f32>) -> vec4<f32> {
    let height = u.levels[level].w;
    var y = line;
    if u.repeat == 1u { y = clamp(y, 0, height - 1); }
    if y < 0 || y >= height { return vec4<f32>(0.0); }
    let start = u.texels[level].z + y * (u.levels[level].z + 1);
    return up_to(level, start, ends.y) - up_to(level, start, ends.x);
}

// The same outline for every pixel, its lines worked out before.
@compute @workgroup_size(8, 8)
fn gather(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(vec2<i32>(id.xy) >= u.drawn.zw) { return; }
    let at = along(vec2<i32>(id.xy) + u.drawn.xy) - u.levels[u.first].xy;
    let x = f32(at.x) + 0.5;
    var sum = vec4<f32>(0.0);
    for (var i = 0u; i < u.spans; i++) {
        let span = u.list[i];
        sum += span.w * stretch(u.first, at.y + i32(span.x), x + span.yz);
    }
    textureStore(out, vec2<i32>(id.xy), sum);
}

// The ends of the outline of radius `r` at `y` across the lines.
fn ends(r: f32, y: f32) -> vec2<f32> {
    let steps = f32(u.spans - 1u);
    let at = clamp((y / (r * u.reach) + 1.0) * 0.5, 0.0, 1.0) * steps;
    let i = min(u32(at), u.spans - 2u);
    return r * mix(u.list[i].yz, u.list[i + 1u].yz, at - f32(i));
}

// The outline of radius `r` around `at`: what it has in all, and how many pixels it is.
var<private> pixels: f32;
fn outline(level: u32, at: vec2<f32>, r: f32) -> vec4<f32> {
    let reach = r * u.reach;
    let line = floor(at.y);
    let middle = at.y - line - 0.5;
    let last = i32(ceil(reach - 0.5 + abs(middle)));
    var sum = vec4<f32>(0.0);
    pixels = 0.0;
    for (var row = -last; row <= last; row++) {
        // How much of the line is within, and where its middle is.
        let top = max(f32(row) - middle - 0.5, -reach);
        let bottom = min(f32(row) - middle + 0.5, reach);
        if bottom <= top { continue; }
        let here = ends(r, 0.5 * (top + bottom));
        sum += (bottom - top) * stretch(level, i32(line) + row, at.x + here);
        pixels += (bottom - top) * (here.y - here.x);
    }
    return sum;
}

// Its size at each pixel by the map there.
@compute @workgroup_size(8, 8)
fn gather_mapped(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(vec2<i32>(id.xy) >= u.drawn.zw) { return; }
    // In eighths of a pixel, as AE has it.
    let d = textureLoad(depth, vec2<i32>(id.xy), 0).r;
    let r = floor(8.0 * u.radius * d) / 8.0 + 0.05;
    let level = min(u32(max(ceil(log2(r * u.reach / WIDE)), 0.0)), u.first);
    let scale = exp2(-f32(level));
    let p = (vec2<f32>(id.xy) + vec2<f32>(u.drawn.xy) + 0.5) * scale;
    let at = select(p, p.yx, u.turned == 1u) - vec2<f32>(u.levels[level].xy);
    var sum = outline(level, at, r * scale);
    var area = pixels;
    if u.rim > 0.0 {
        let rim = u.rim * (0.4 + 36.0 / max(u.area * r * r, 17.0));
        sum = (1.0 + rim) * sum - rim * outline(level, at, r * scale * RIM);
        area = (1.0 + rim) * area - rim * pixels;
    }
    textureStore(out, vec2<i32>(id.xy), sum / area);
}
