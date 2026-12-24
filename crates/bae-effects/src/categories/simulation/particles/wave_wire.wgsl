// A line of Wave World's wire frame.
struct Shown {
    @builtin(position) at: vec4f,
    @location(0) color: vec4f,
}
@vertex
fn corner(@location(0) at: vec4f, @location(1) color: vec4f) -> Shown {
    return Shown(at, color);
}
@fragment
fn line(v: Shown) -> @location(0) vec4f {
    return v.color;
}
