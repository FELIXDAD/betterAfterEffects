// CC Ball Action (AE 26.2.1): the picture as a sheet of balls in space, two pixels more
// than twice Grid Spacing apart, that cut into each other. An instance is a ball.
struct Balls {
    // The part drawn, in pixels of the layer; the layer in its texture.
    view: vec4f,
    source: vec4f,
    size: vec2f,
    scale: f32,
    // Half the way from one to the next, and how large they are.
    cell: f32,
    radius: f32,
    turn: f32,
    twist: f32,
    displace: f32,
    scatter: f32,
    scatter_turn: f32,
    shading: f32,
    seed: u32,
    columns: u32,
    coloring: u32,
    axis: u32,
    twist_by: u32,
    displace_by: u32,
    // The steps of a whole number's picture, or 0.
    levels: f32,
    // CC Star Burst.
    stars: u32,
    // How wide the rims are, in pixels of the picture drawn.
    rim: f32,
    // The comp's camera (`comp_view.rs`): right, down and away, each with how far along that
    // axis of the comp it stands; its zoom, 0 when there is none.
    view_right: vec4f,
    view_down: vec4f,
    view_away: vec4f,
    zoom: vec4f,
}
// What is opaque: after a few blends of half floats that is a step or two below 1.
const WHOLE = 0.9985;
@group(0) @binding(0) var<uniform> u: Balls;
// The layer for `cells`; for the balls what that writes, a pixel for each.
@group(0) @binding(1) var src: texture_2d<f32>;
@group(0) @binding(2) var out: texture_storage_2d<rgba16float, write>;
struct Ball {
    @builtin(position) at: vec4f,
    // From its middle, in pixels of the picture drawn.
    @location(0) off: vec2f,
    @location(1) @interpolate(flat) color: vec4f,
    // How far it is, how large it looks, and that in pixels.
    @location(2) @interpolate(flat) body: vec3f,
}
fn camera() -> f32 {
    return 1.20710678 * u.size.x;
}
fn middle_of(place: vec2u) -> vec2f {
    return (1.0 + 2.0 * vec2f(place)) * u.cell + 0.5;
}
// The mean of the pixel in the middle, or of the middle half or all of the ball's cell.
@compute @workgroup_size(8, 8)
fn cells(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= textureDimensions(out)) { return; }
    let side = select(select(1.0, u.cell + 1.0, u.coloring == 2u), 2.0 * u.cell + 1.0, u.coloring == 3u);
    let reach = 0.5 * max(side * u.scale, 1.0);
    let middle = middle_of(id.xy) * u.scale + u.source.xy;
    let lo = middle - reach;
    let hi = middle + reach;
    var sum = vec4f(0.0);
    var all_of_it = 0.0;
    for (var y = i32(floor(lo.y)); f32(y) < hi.y; y++) {
        for (var x = i32(floor(lo.x)); f32(x) < hi.x; x++) {
            let p = vec2f(f32(x), f32(y));
            let part = min(hi, p + 1.0) - max(lo, p);
            let w = max(part.x, 0.0) * max(part.y, 0.0);
            all_of_it += w;
            // Clear outside the layer.
            if x >= 0 && y >= 0 && p.x < u.source.z && p.y < u.source.w {
                sum += w * textureLoad(src, vec2i(x, y), 0);
            }
        }
    }
    var mean = sum / all_of_it;
    // (A ball's place and turn may come from it too.)
    if u.levels > 0.0 { mean = floor(mean * u.levels + 0.5) / u.levels; }
    // No ball where the picture is not whole.
    if u.stars == 0u && mean.a < WHOLE { mean = vec4f(0.0); }
    textureStore(out, id.xy, mean);
}
fn random3(id: u32) -> vec3f {
    var v = vec3u(id, id ^ 0x9e3779b9u, id ^ 0x85ebca6bu) ^ vec3u(u.seed);
    for (var i = 0; i < 2; i++) { v = (v ^ (v >> vec3u(16u))) * 0x7feb352du; }
    return vec3f(v >> vec3u(8u)) / 16777216.0;
}
fn turned(p: vec3f, angle: f32) -> vec3f {
    var q = p;
    let c = cos(angle);
    let s = sin(angle);
    // X, then Y, then Z, as far as the axis has them.
    if u.axis == 1u || u.axis == 4u || u.axis == 5u || u.axis >= 7u { q = vec3f(q.x, c * q.y - s * q.z, s * q.y + c * q.z); }
    if u.axis == 2u || u.axis == 4u || u.axis == 6u || u.axis == 7u || u.axis == 9u { q = vec3f(c * q.x + s * q.z, q.y, c * q.z - s * q.x); }
    if u.axis == 3u || (u.axis >= 5u && u.axis <= 9u) {
        let far = angle * select(1.0, 15.0, u.axis >= 8u);
        q = vec3f(cos(far) * q.x - sin(far) * q.y, sin(far) * q.x + cos(far) * q.y, q.z);
    }
    return q;
}
@vertex
fn vertex(@builtin(vertex_index) corner: u32, @builtin(instance_index) id: u32) -> Ball {
    let place = vec2u(id % u.columns, id / u.columns);
    let root = middle_of(place);
    let whole = textureLoad(src, vec2i(place), 0);
    let c = whole.rgb / max(whole.a, 0.00001);
    // (A pixel is at its corner here, as in AE.)
    let middle = root - 0.5 - 0.5 * u.size;
    let share = middle / u.size;
    let grey = dot(c, vec3f(1.0 / 3.0));
    var w = 0.0;
    switch u.twist_by {
        case 1u: { w = share.x + 0.5; }
        case 2u: { w = share.y + 0.5; }
        case 3u: { w = abs(share.x); }
        case 4u: { w = abs(share.y); }
        case 5u: { w = 2.0 * length(middle) / length(u.size); }
        case 6u: { w = random3(id).x; }
        case 7u: { w = c.r; }
        case 8u: { w = c.g; }
        case 9u: { w = c.b; }
        case 10u: { w = grey; }
        case 11u: { w = abs(share.x) + abs(share.y); }
        case 12u: { w = abs(share.x + share.y); }
        default: { w = 0.5 * (share.y + 0.5) + abs(share.x); }
    }
    var p = vec3f(middle, 0.0);
    // The amount is in 640ths of the layer's width.
    let displaced = u.displace * u.size.x / 640.0;
    // The middle is 128 of 255 where there are whole numbers.
    let from_grey = 2.0 * c - 1.0 - select(0.0, 1.0 / u.levels, u.levels > 0.0);
    switch u.displace_by {
        case 1u: { p.z = -from_grey.r; }
        case 2u: { p.z = -from_grey.g; }
        case 3u: { p.z = -from_grey.b; }
        case 4u: { p.z = 2.0 - 4.0 * grey; }
        case 5u: { p.z = -2.0 * (max(c.r, max(c.g, c.b)) - min(c.r, min(c.g, c.b))); }
        case 6u: { p += displaced * vec3f(from_grey.rg, 0.0); p.z = -from_grey.b; }
        case 7u: { p.z = 2.0 * length(middle) / u.size.x - 1.0; }
        case 8u: { p.z = 2.0 * (abs(middle.x) + abs(middle.y)) / u.size.x - 1.0; }
        default: {
            // Round a ball as high as the layer, as a map is round the earth.
            let far = 6.28318531 * share * vec2f(1.0, 0.5);
            let part = 0.01 * u.displace;
            let on = 0.5 * u.size.y * vec3f(cos(far.y) * sin(far.x), sin(far.y), -cos(far.y) * cos(far.x));
            p = vec3f(mix(middle, on.xy, part), 6.4 / u.size.x * on.z);
        }
    }
    p.z *= displaced;
    if u.scatter != 0.0 {
        // Two throws, that Scatter Motion takes turns with.
        let one = random3(id ^ 0x2545f491u) - random3(id ^ 0x71c9f3a7u);
        let two = random3(id ^ 0x1b873593u) - random3(id ^ 0x4f6cdd1du);
        let thrown = one * cos(u.scatter_turn) + two * sin(u.scatter_turn);
        p += u.size.x / 320.0 * u.scatter * thrown;
    }
    p = turned(p, u.turn + u.twist * (1.0 - w));
    var away = camera() + p.z;
    var near = camera() / max(away, 1.0);
    if u.zoom.x > 0.0 {
        let way = p - vec3f(u.view_right.w, u.view_down.w, u.view_away.w);
        away = dot(way, u.view_away.xyz);
        near = u.zoom.x / max(away, 1.0);
        p = vec3f(dot(way, u.view_right.xyz), dot(way, u.view_down.xyz), away);
    }
    let reach = u.radius * near * u.scale;
    let off = (vec2f(f32(corner & 1u), f32(corner >> 1u)) * 2.0 - 1.0) * reach;
    let seen = p.xy * near + 0.5 * u.size + 0.5 + off / u.scale;
    let ndc = (seen - u.view.xy) / u.view.zw * 2.0 - 1.0;
    // Nothing of those behind the camera, nor where there is none.
    let gone = away <= 1.0 || whole.a <= 0.0 || reach <= 0.0;
    return Ball(vec4f(ndc.x, -ndc.y, 0.0, select(1.0, 0.0, gone)), off, whole, vec3f(away, u.radius * near, reach));
}
// CC Star Burst: the same balls, thrown about. They come from more than twice as far as
// the camera is, to a third of that far, again and again.
@vertex
fn star(@builtin(vertex_index) corner: u32, @builtin(instance_index) id: u32) -> Ball {
    let place = vec2u(id % u.columns, id / u.columns);
    let color = textureLoad(src, vec2i(place), 0);
    let thrown = random3(id ^ 0x2545f491u) - random3(id ^ 0x71c9f3a7u);
    let p = middle_of(place) - 0.5 - 0.5 * u.size + u.scatter * thrown.xy;
    let away = 1.0 / 3.0 + 2.0 * fract(1.0 / 3.0 - u.turn + 0.5 * u.scatter * thrown.z / camera());
    let near = 1.0 / away;
    let reach = u.radius * near * u.scale;
    let off = (vec2f(f32(corner & 1u), f32(corner >> 1u)) * 2.0 - 1.0) * reach;
    let seen = p * near + 0.5 * u.size + 0.5 + off / u.scale;
    let ndc = (seen - u.view.xy) / u.view.zw * 2.0 - 1.0;
    // It fades in as it comes, and away before it goes past.
    let there = saturate(7.5 * min(away - 1.0 / 3.0, 7.0 / 3.0 - away));
    let gone = there * color.a <= 0.0 || reach <= 0.0;
    return Ball(vec4f(ndc.x, -ndc.y, 0.0, select(1.0, 0.0, gone)), off, color * there, vec3f(away * camera(), u.radius * near, reach));
}
struct Drawn {
    @location(0) color: vec4f,
    @builtin(frag_depth) depth: f32,
}
fn drawn(b: Ball, rim: bool) -> Drawn {
    let far = dot(b.off, b.off);
    let reach = b.body.z;
    let full = reach - u.rim;
    let cover = saturate((reach * reach - far) / (reach * reach - full * abs(full)));
    // The rims, and what is not opaque, go over what is behind them, once that is drawn.
    if cover <= 0.0 || (cover * b.color.a < WHOLE) != rim { discard; }
    let r = min(1.0, far / (reach * reach));
    // Not round but a paraboloid, as deep as it looks wide.
    let near = b.body.x - b.body.y * (1.0 - r);
    let lit = 1.0 - 0.5 * u.shading * r;
    let color = vec4f(min(b.color.rgb * lit, vec3f(b.color.a)), b.color.a) * cover;
    return Drawn(color, saturate(1.0 / max(near, 1.0)));
}
@fragment
fn inside(b: Ball) -> Drawn {
    return drawn(b, false);
}
@fragment
fn rim(b: Ball) -> Drawn {
    return drawn(b, true);
}
