// HDR Compander (ADBE Compander): what is brighter than white, up to `gain`, as 0 to 1 for
// effects that cannot do more, and back. Below black the same, mirrored. Each channel of the
// straight colour (AE 26.2.1: 154 rows of 38 colours at 8 and 32 bpc, at most 1 of 255 off).
fn hdr_compander(c: vec4f, px: BaePixel) -> vec4f {
    // Not infinite, which later effects make NaN of.
    let most = vec3f(1e18);
    let v = bae_unpremultiply(c).rgb;
    let a = min(abs(v), most);
    var out: vec3f;
    if params.mode == 1u {
        out = pow(a / params.gain, vec3f(1.0 / params.gamma));
    } else {
        out = pow(a, vec3f(params.gamma)) * params.gain;
    }
    return vec4f(sign(v) * min(out, most) * c.a, c.a);
}
