// As CC Grid Wipe of AE 26.2.1. A front moves out from the center, Border (of the
// layer's width) deep; behind it the lines of a grid grow until they meet in the
// middle of its cells. In reverse what goes is what stays at the rest of the way.
fn cc_grid_wipe(input_color: vec4f, px: BaePixel) -> vec4f {
    let src = bae_premultiply(bae_input_straight(input_color));
    let reverse = params.reverse_transition != 0u;
    let done = clamp(params.completion, 0.0, 1.0);
    if done <= 0.0 { return src; }
    if done >= 1.0 { return vec4f(0.0); }
    let t = select(done, 1.0 - done, reverse);
    let size = vec2f(frame.layer_bounds.max - frame.layer_bounds.min);
    let extent = max(abs(params.center - vec2f(frame.layer_bounds.min)),
        abs(vec2f(frame.layer_bounds.max) - params.center));
    let a = radians(params.rotation);
    let c = cos(a);
    let s = sin(a);
    // (From the pixel's corner.)
    let d = vec2f(px.pos) - params.center;
    let p = vec2f(c * d.x + s * d.y, c * d.y - s * d.x);
    let border = max(params.border * 0.01 * size.x, 0.001);
    var at = abs(p.y);
    var farthest = length(extent);
    if params.shape == 1u { farthest = extent.x * abs(s) + extent.y * abs(c); }
    if params.shape == 3u { at = max(abs(p.x), abs(p.y)); }
    let front = t * (farthest + border);
    let back = front - border;
    var grown = (front - at) / border;
    if params.shape == 2u {
        // Of the distances' squares.
        grown = (front * front - dot(p, p)) / (front * front - back * abs(back));
    }
    let pitch = max(size.x / params.tiles, 0.001);
    let lines = abs(fract(p / pitch + 0.5) - 0.5) * pitch;
    let past = (min(lines.x, lines.y) - grown * pitch * 0.5) * 0.70710678;
    return src * saturate(select(1.0 + past, -past, reverse));
}
