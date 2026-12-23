// An effect's premultiplied result as the next one gets it
// (`bae_render::Store`): 8 and 16 bpc hold nothing outside black and white, and
// After Effects' straight colour and alpha are whole numbers in most places.
// Half a level goes up there. The levels come from half floats, which GPUs
// write without rounding: up to a 1024th of them is lost.
fn fx_stored(c: vec4f, how: u32) -> vec4f {
    if how == 1u { return c; }
    let a = saturate(c.a);
    let rgb = clamp(c.rgb, vec3f(0.0), vec3f(a));
    if how == 0u || a == 0.0 { return vec4f(rgb, a); }
    let steps = select(255.0, 32768.0, how == 3u);
    let level = vec4f(rgb / a, a) * steps;
    let n = floor(level + min(level / 1024.0, vec4f(0.09375)) + 0.5);
    // Exactly 1 at the top, which a GPU's division can miss: what is opaque
    // hides the layers below.
    let whole = select(n / steps, vec4f(1.0), n >= vec4f(steps));
    return vec4f(whole.rgb * whole.a, whole.a);
}
