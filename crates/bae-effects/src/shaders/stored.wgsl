// An effect's premultiplied result as the next one gets it
// (`bae_render::Store`): 8 and 16 bpc hold nothing outside black and white, and
// After Effects' straight colour and alpha are whole numbers in most places.
// Half a level goes up there, and half floats, which GPUs write without
// rounding, have lost up to an eighth of one: hence 19/32.
fn fx_stored(c: vec4f, how: u32) -> vec4f {
    if how == 1u { return c; }
    let a = saturate(c.a);
    let rgb = clamp(c.rgb, vec3f(0.0), vec3f(a));
    if how == 0u || a == 0.0 { return vec4f(rgb, a); }
    let steps = select(255.0, 32768.0, how == 3u);
    let alpha = floor(a * steps + 0.59375) / steps;
    return vec4f(floor(rgb / a * steps + 0.59375) / steps * alpha, alpha);
}
