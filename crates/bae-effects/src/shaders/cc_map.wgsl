// The layer a CC effect goes by, as AE 26.2.1 hands it over: stretched to the size of
// the effect's layer (each axis larger by a line between two pixels, with nothing
// beside the layer; smaller by the mean of what a pixel covers), then one Property.
struct Map {
    image: FxImage,
    size: vec2u,
    property: u32,
    straight: u32,
    // How many whole numbers to one, or 0.
    steps: f32,
}
@group(0) @binding(0) var<uniform> u: Map;
@group(0) @binding(1) var src: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<WORKING_FORMAT, write>;

// `r`: pixels of the image to one of the layer.
fn first(t: f32, r: f32) -> i32 {
    return i32(floor(select((t + 0.5) * r - 0.5, t * r, r > 1.0)));
}

fn last(t: f32, r: f32) -> i32 {
    return select(first(t, r) + 1, i32(ceil(t * r + r)) - 1, r > 1.0);
}

fn share(k: i32, t: f32, r: f32) -> f32 {
    let at = f32(k);
    if r > 1.0 { return max(min(t * r + r, at + 1.0) - max(t * r, at), 0.0) / r; }
    return max(1.0 - abs(at + 0.5 - (t + 0.5) * r), 0.0);
}

// A share of each channel, less what is past the last whole number.
fn mixed(c: vec3f, shares: vec3f) -> f32 {
    if u.steps == 0.0 { return dot(c, shares); }
    return floor(dot(floor(c * u.steps + 0.5), shares) + 0.002) / u.steps;
}

// Luminance and Lightness count what is transparent as dark, the others do not; where
// the picture is a surface (`straight`) none does.
fn cc_property(c: vec4f) -> f32 {
    let own = fx_unpremult(c).rgb;
    let spread = max(own.r, max(own.g, own.b)) - min(own.r, min(own.g, own.b));
    let seen = select(c.rgb, own, u.straight != 0u);
    switch u.property {
        case 1u: { return own.r; }
        case 2u: { return own.g; }
        case 3u: { return own.b; }
        case 4u: { return c.a; }
        case 6u: { return mixed(seen, vec3f(1.0 / 3.0)); }
        // (What is off by the last bits is still grey.)
        case 7u: { return select(0.0, fx_hsl(own).x, spread > 0.001); }
        case 8u: { return spread; }
        default: { return mixed(seen, vec3f(0.3039, 0.5298, 0.1663)); }
    }
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= u.size) { return; }
    let t = vec2f(id.xy);
    let r = vec2f(u.image.size) / vec2f(u.size);
    var c = vec4f(0.0);
    for (var y = first(t.y, r.y); y <= last(t.y, r.y); y++) {
        let down = share(y, t.y, r.y);
        for (var x = first(t.x, r.x); x <= last(t.x, r.x); x++) {
            c += down * share(x, t.x, r.x) * fx_load(src, u.image, vec2i(x, y), false);
        }
    }
    textureStore(dst, id.xy, vec4f(vec3f(saturate(cc_property(c))), 1.0));
}
